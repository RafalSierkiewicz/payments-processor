# payments-processor

A streaming CSV transaction engine. Reads a transactions CSV (deposits, withdrawals, disputes, resolves, chargebacks). 
Applies them per-client accounts, and writes the resulting account state CSV to stdout.

```bash
cargo run --release -- transactions.csv > accounts.csv
```

Input columns: `type, client, tx, amount`. Output columns:
`client, available, held, total, locked`.

---

## Build, run, test

```bash
cargo build --release
cargo run --release -- transactions.csv > accounts.csv

cargo test 
cargo clippy 
cargo fmt --check
```

The CLI takes a single positional argument (path to the transactions CSV) and writes the accounts CSV to stdout — redirect with `>` as shown.

---

## Architecture

Key shapes:

- **`UserAccountHandler::handle(&mut self, TransactionEvent)`** — top of the domain. Routes the event to the per-client `UserAccount`
- **`UserAccount`** is a typestate: `Active(ActiveAccount)` or `Frozen(FrozenAccount)`. 
Only the active variant exposes mutating `handle`, so "frozen accounts can't be mutated".
- **`Funds`** is the only place that touches the balance math; it errors with `InsufficientFunds` rather than silently going negative. `Funds` is guaranteed to leave its state unmodified on the error path.

---

## Business decisions / assumptions

These are the choices this implementation makes:

1. **Dispute / Resolve / Chargeback apply to deposits only.** 
Math (`available -= amount`, `held += amount`, `total unchanged`) only makes sense for a deposit.
Disputing a withdrawal has no well-defined reason to apply, so we treat such events as partner-side errors and ignore them.

2. **Frozen accounts reject all subsequent events.** 
Once an account is locked by a chargeback, any further actions for that client returns`AccountFrozen`. 
The account remains in the map. Its last known balances stay visible in the output (with `locked = true`).

3. **Duplicate transaction IDs are idempotent no-ops.** 
If a deposit/withdrawal repeats an existing id, the second one is silently dropped.
We never double-credit or double-debit, and never reset an existing tx's status.

4. **Unknown referenced txs in disputes/resolves/chargebacks are silently ignored.** 
A `dispute` against a tx id we've never seen is treated as referring to a partner's transaction and skipped without error.

5. **Resolve / Chargeback against a non-disputed tx is silently ignored.**
The state machine only acts on `Deposit` + `Disputed`; anything else already resolved, already chargedback, never disputed, references a withdrawal) is a partner-side error and falls through to a no-op.

6. **Stream-level errors do not stop processing.** 
A malformed event or a domain rejection (insufficient funds, dispute on the wrong tx shape) is dropped for that single row, with a note that on the prod this should be either alerted of thrown as error.
The engine keeps reading the next row. 
Per-row CSV parse errors *do* stop the stream — they indicate the input itself is unusable.

7. **Output ordering is unspecified.** 
Accounts are streamed out of a `HashMap`, so client order varies between runs. 
---

## Error model

A single `thiserror` enum, `domain::accounting::errors::AccountingError`, with two variants:

- `InsufficientFunds` — withdrawal or dispute-hold would drive a balance below zero.
- `AccountFrozen` — any event dispatched to a chargedback account.

## Account lifecycle

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Active: init (first event<br/>creates the entry)
    Active --> Frozen: any deposit's chargeback completes
    Frozen --> [*]: terminal
```

`Frozen` is terminal in the sense that no event can move the account back to `Active`. 
Events dispatched to a frozen account return `AccountingError::AccountFrozen` the entry stays in the map and its final balances appear in the output with `locked = true`.

## Deposit dispute lifecycle

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Undisputed: deposit recorded<br/>credit available
    Undisputed --> Disputed: dispute<br/>available → held
    Disputed --> Resolved: resolve<br/>held → available
    Disputed --> Chargedback: chargeback<br/>held removed
    Resolved --> [*]
    Chargedback --> [*]
```
## Example

```mermaid
sequenceDiagram
    participant CSV as CSV row
    participant H as UserAccountHandler
    participant A as UserAccount #1
    participant F as Funds

    CSV->>H: deposit, client=1, tx=1, amount=100
    H->>A: dispatch
    A->>F: credit 100
    Note over A,F: status[tx=1] = Undisputed<br/>available=100, held=0

    CSV->>H: withdrawal, client=1, tx=2, amount=100
    H->>A: dispatch
    A->>F: debit 100
    Note over A,F: status[tx=2] = Undisputed<br/>available=0, held=0

    CSV->>H: dispute, client=1, tx=1
    H->>A: dispatch
    A->>F: hold 100
    Note over A,F: status[tx=1] = Disputed<br/>available=-100, held=100

    CSV->>H: chargeback, client=1, tx=1
    H->>A: dispatch
    A->>F: chargeback 100
    Note over A,F: status[tx=1] = Chargedback<br/>available=-100, held=0<br/>account → Frozen
```
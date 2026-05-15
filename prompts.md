### Spin up the CLI interface

Bootstrap a minimal CLI for the payments-processor crate, invoked as
`cargo run -- transactions.csv > accounts.csv`, using `clap` for argument
parsing. Scope is scaffolding only: clap-derived `Args { input: PathBuf }`,
a thin `main.rs` that locks/buffers stdout, and a `lib.rs` exposing
`run(input: &Path, output: impl Write) -> anyhow::Result<()>` that opens
the input file (surfacing missing-file errors with context) and writes
nothing yet — leaving a clean seam for the future transaction-processing
engine. No design doc; proceed straight to implementation. On top of that,
add project-level `rustfmt.toml` and clippy configuration (`[lints]` in
`Cargo.toml` plus `clippy.toml`) aligned with `CLAUDE.md` (forbid
`unsafe_code`, deny `unwrap_used`, warn `clippy::pedantic`, allow
unwrap/expect in tests).

### Domain modelling (handling transitions)

A few discussion prompts that, given the existing `src/domain/` scaffold,
would shape the same domain layer the implementation now has:

- I'll be introducing newtypes like `UserId(u16)` and `TransactionId(u32)`
  reused by the CSV parser, engine and tests, plus a `Decimal`-based
  amount type with 4-dp precision. Where do these belong in a Rust crate —
  co-located with one consumer, or in a shared module?

- For the per-client balance: would you keep a materialised
  `Funds { available, held }` or decompose it into `credits / debits /
  held`? Disputes and chargebacks move money between buckets, does that
  change the answer?

- Look at my `TransactionEvent` enum — `client` and `tx` repeat on every
  variant, and only deposit/withdrawal carry an amount. Is this shape
  smelly, and if so what's the rusty refactor? Where should CSV-shaped
  rows be reconciled with the cleaner domain shape?

- For event-sourced state on `UserAccount`: mutable aggregate with
  `&mut self` apply, or immutable returning a new account each time? And
  if `apply` ends up not using the event's `client` field, what does that
  tell us about where routing should live?

- Chargeback freezes an account permanently. I'd like the "frozen account
  can't be mutated" rule enforced at compile time, not by a runtime check.
  Boolean flag, a `state: AccountState` field, or an enum-of-structs where
  `handle` only exists on the active variant? Also, the frozen variant
  should retain transaction history but expose it read-only.

- For the `Active → Frozen` transition itself: `From<ActiveAccount> for
  FrozenAccount` wants an owned value, but `dispatch` is on `&mut self`.
  What are the options (`mem::replace`, `Option::take`, by-value `dispatch`
  with `remove/insert` in the handler) and how do they actually compare in
  hash lookups and allocations on the hot path?

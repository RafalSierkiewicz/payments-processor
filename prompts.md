### Goal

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

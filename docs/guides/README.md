# Learn Stane

Start with the [one-penny test](controls.md). The [quick tour](quick-tour.md) introduces decisions, values and guards.

## Install the CLI

Use Rust 1.89 or newer. Run these commands from the repository root.

```text
cargo install --locked --offline --path .
stane scenario examples/controls
```

You can also use `cargo run --quiet --locked --offline --` in place of `stane`.

## Follow a path

1. [First program](first-program.md) · [Add an agent](add-an-agent.md) · [Decisions](decisions.md) · [Tests](test-decisions.md)
2. [Fundamentals](fundamentals.md) · [Types](types.md) · [Collections](collections.md) · [Modules](modules.md)
3. [Guards](guards.md) · [Borrowing](borrowing.md) · [Agent tasks](orchestration.md)
4. [Applications](applications.md) · [Branching](branching.md) · [Guard diagnostics](guard-diagnostics.md) · [CLI tools](tools.md)

All examples run with invented data. Server adapters, the desktop viewer and live connectors are separate from this language distribution.

## When a run stops

Read the diagnostic code, file and position first. Check the input type and the first failing requirement. A missing or changed import lock needs explicit review before you update it. See [guard diagnostics](guard-diagnostics.md) and [the CLI tools](tools.md).

## Glossary

- **Scenario** — a runnable Stane program that sets up a situation and its decisions.
- **Guard** — a requirement that must hold before a decision or step can proceed.
- **Agent** — a participant in a scenario that makes decisions and performs tasks.
- **Borrow** — using a value or resource temporarily without taking ownership of it.
- **Receipt** — a record showing what a run decided or produced, kept for later review.

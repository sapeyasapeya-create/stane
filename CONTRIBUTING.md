# Contributing to Stane

A good contribution starts with a decision someone can explain. You can help by describing a workflow, questioning a rule, testing a release or improving the language. You do not need to know Rust to contribute a scenario.

## Start with a case

Imagine a repairs agent asks for an inspection. A visit is already booked and the agent has approval. Should the queue get another entry? Read the [four existing scenarios](tests/fixtures/applications/repairs/main.stane) and the [rule](tests/fixtures/applications/repairs/guard.stane).

A useful fifth case might combine a closed repair **and** an existing visit. Write down which reason should win. Check the order of the requirements, then add the case to a local copy. Show the expected decision and separately explain how you would check for zero new visits.

Use invented data. Please keep client records, internal service names, credentials, model transcripts and private prompts out of issues, commits and test output. Report potential vulnerabilities [privately](SECURITY.md).

## Use the method on Stane itself

| Before merging | Evidence to share |
| --- | --- |
| Describe one change | Who needs it, the current behaviour and the proposed result. For a language feature, show a short Stane example. |
| Identify the boundary | Who supplies trusted facts? Who owns the action? What happens if a model, dependency or approval is wrong? |
| Make the failure visible | Add a regression case that fails before the fix. Pair it with a permitted case. For a writer change also check retries and count actual effects. |
| Check the whole path | Run the relevant commands below, update examples and explain any untested integration. Explain any compatibility changes in the pull request. |
| Review independently | Ask another person to review high-impact changes. A coding agent can help prepare a patch. A person owns the result and the decision to merge it. |

A typo or explanation needs a clear diff and a check of the rendered result. It does not need an artificial failure scenario.

## Run the checks

Use Rust 1.89 or newer from the repository root. These checks require no model or service credentials.

```text
cargo test --locked --offline
cargo run --quiet --locked --offline -- scenario examples/controls
cargo run --quiet --locked --offline -- scenario tests/fixtures/applications/repairs/main.stane
cargo run --quiet --locked --offline -- scenario tests/fixtures/source.stane
```

The [CI workflow](.github/workflows/ci.yml) runs core tests with Rust 1.89 and stable, scans the source, and tests the archive in a clean directory. It deliberately passes `approved: false` to the [source review rule](tests/fixtures/source.stane). An unexpected permit fails the job.

Runtime, compiler and CLI changes belong in Rust. Write language examples and scenarios in Stane using braces and `//` comments. Keep the [specification](docs/SPECIFICATION.md) and [grammar](docs/grammar/program.ebnf) in sync with syntax changes. The examples here are compiler and documentation fixtures. Keep standalone applications and editor tooling in their own projects.

## Keep the history easy to review

1. Open a focused issue before changing syntax, authority or compatibility. For a small correction, a pull request is enough.
2. Branch from the current default branch. Use a short name such as `fix/duplicate-visit`. Make each commit describe one change in plain English, for example `Reject a second inspection when a visit is already queued`.
3. Keep tests with the change they protect. Remove debugging output and combine abandoned attempts on your own branch before review. Preserve authorship and avoid rewriting shared history.
4. In the pull request, include the scenario, checks run, any gaps and a way to undo a risky change. For an agent-assisted change, explain what you independently verified.
5. Maintainers should preserve useful individual commits and fold incidental fixups into the relevant change. Follow [the release criteria](docs/ROADMAP.md#the-first-release) before making a version public.

## Community and licensing

Follow the [code of conduct](https://github.com/stane-lang/.github/blob/main/CODE_OF_CONDUCT.md). By submitting an original contribution for inclusion you offer it under both [MIT and Apache-2.0](LICENSE), allowing recipients to choose either. Flag third-party material and its terms before inclusion.

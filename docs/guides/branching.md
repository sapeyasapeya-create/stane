# Stop a task before it asks another agent

[Learning path](README.md) · [Route a repair](applications.md) · Runnable examples

An unreadable invoice should go back to a person. Asking another agent to guess the amount adds cost without fixing the missing evidence. This lesson uses a two-call budget, an early return and a guard that checks the ledger independently.

## Follow the £184.50 invoice

With the [CLI installed](README.md#install-the-cli), run these from the repository root.

```text
stane check tests/fixtures/applications/invoices/main.stane
stane task tests/fixtures/applications/invoices/read.stane
stane scenario tests/fixtures/applications/invoices/main.stane
```

The [task](../../tests/fixtures/applications/invoices/read.stane) imports `Extract` and `usable` from [amounts.stane](../../tests/fixtures/applications/invoices/amounts.stane). The reader returns pence and a legibility flag. Look for this branch in `ReadInvoice`.

```stane
if usable(invoice) {
    let review = ask Checker<Result<Int, Stop>>(invoice)
    match review {
        Ok(pence) => { return accept(pence) }
        Err(why) => { return disputed(why) }
    }
} else {
    return unreadable(invoice)
}
```

Every path produces `Result<Args, Stop>`. A legible, positive amount allows a second call. `Ok(18450)` produces a proposal. `Err(Stop.Disputed)` stops the application. An unreadable document uses only the first call. Delete the `Err` arm and the compiler will flag the missing outcome, even if the recorded checker always says `Ok`.

The [guard](../../tests/fixtures/applications/invoices/guard.stane) independently compares the proposal with a ledger. The [four scenarios](../../tests/fixtures/applications/invoices/main.stane) try a match, a difference of one penny, withdrawn approval and several failed checks together. Checks run in order, so a duplicate wins over a mismatched amount in the last scenario.

## Try the one-call path

Copy the entire `invoices` folder to `practice-invoice` at the repository root, including both lock files. Replace the mock in `practice-invoice/read.stane` with the following.

```stane
mock ReadInvoice("Blurry scan of INV-42") {
    Reader => new Extract { pence: 18450, legible: false }
}
```

Run `stane task practice-invoice/read.stane`. The result contains `Unreadable`. There is no `Checker` reply because the second call never happens. All scenarios in this entry share one recording. In the practice copy, change all four `expect` lines to `expect Stopped(Unreadable)`. Run `stane scenario practice-invoice/main.stane`. Even prior approval cannot turn a missing proposal into an action.

Try changing only a comment in `practice-invoice/amounts.stane`. Checking `main.stane` should now report `ST141`. Review the change. If it was intentional, run `stane lock practice-invoice/read.stane` and check again. Update the lock on the **importing component**. An edit to the separate finance library would require reviewing and locking `guard.stane`. Ordinary checks leave both locks alone.

## Can a positive agent review override a failed build?

Copy the [release example](../../tests/fixtures/applications/releases/main.stane) and its two sibling files into `practice-release`. Run `stane scenario practice-release/main.stane`. The child reviewer reports `Checks.Failed`, so the task stops with `MissingTests` before the guard runs.

In [the task](../../tests/fixtures/applications/releases/review.stane), change the mock's final reply in your copy.

```stane
Reviewer => Checks.Green(new Change { build: "b42", percent: 5 })
```

Now change the scenario in `practice-release/main.stane` one row at a time. Keep `reviewed: "b42"` and `approved true`. Run the scenario after each change.

| Pipeline fact `testsPassed` | Agreed rollout `agreed` | Expected line |
| --- | --- | --- |
| `true` | `5` | `expect Apply(QueueCanary)` |
| `false` | `5` | `expect Reject(FailedTests)` |
| `true` | `3` | `expect Reject(OutsideLimit)` |

The proposed 5% is inside the permitted range of 1–10%. The [rule](../../tests/fixtures/applications/releases/guard.stane) also requires the exact percentage the reviewer agreed to. A simulation never deploys a build. For a real deployment, verify the outcome separately at the destination.

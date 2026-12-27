# Test an agent's proposal and share its guard

[Learning path](README.md) · [Syntax diagram](../assets/syntax.svg) · [Invoice application](../../examples/controls/invoice.stane)

An agent proposes £184.51 for an invoice. The ledger shows £184.50. A reviewer already approved the action. Should the invoice reach the review queue?

Stane lets you answer that question with a **scenario**. You give the guard a proposed request, independent facts, an approval state and an expected decision. The test checks the exact operation or reason. All the data in this lesson is synthetic.

## 1. Run the scenarios

Use Rust 1.89 or newer and start in the repository root. The example applications include their reviewed dependency locks.

```text
cargo run --quiet --locked --offline -- scenario examples/controls
```

The four applications contain 14 scenarios. The summary should read `Stane scenarios: 14 passed, 0 failed`. A rejection counts as a passing test when the scenario expected that rejection.

| Application | Question to answer |
| --- | --- |
| [Invoice](../../examples/controls/invoice.stane) | Can a one-penny difference get through with approval? |
| [Expenses](../../examples/controls/expenses.stane) | What happens when the amount matches but the team is wrong? |
| [Equipment](../../examples/controls/equipment.stane) | Can a laptop be booked for a week if another booking starts tomorrow? |
| [Software rollout](../../examples/controls/rollout.stane) | Can a 5% rollout become 9% when the cap is 10%? |

The command `stane scenario` selects scenarios only. `stane test` includes them alongside ordinary native tests. Neither command contacts a register or submits a write.

## 2. Try the invoice yourself

Run just the invoice scenarios, then evaluate the [same proposal](../../examples/controls/invoice.txt) to see the decision directly.

```text
cargo run --quiet --locked --offline -- scenario examples/controls/invoice.stane
cargo run --quiet --locked --offline -- eval examples/controls/invoice.stane ReviewInvoice examples/controls/invoice.txt
```

The second command prints `Decision.Reject(Reason.InvalidAmount)`. Find this scenario in [invoice.stane](../../examples/controls/invoice.stane).

```stane
scenario "One penny over the ledger" {
    request new Args { proposedPence: 18451 }
    facts new Facts { recordedPence: 18450, duplicate: false }
    approved true
    expect Reject(InvalidAmount)
}
```

The amounts are integer pence. Try these changes to a scratch copy of `invoice.txt`. Substitute that copy's path as the final argument to `eval`.

| Proposed pence | Recorded pence | Approved | Expected decision |
| --- | --- | --- | --- |
| 18451 | 18450 | true | `Reject(InvalidAmount)` |
| 18450 | 18450 | true | `Apply(QueueReview)` |
| 18450 | 18450 | false | `Hold(NeedsApproval)` |

**Try a failing test.** In a scratch copy of the whole `examples/controls` directory, change only `18451` to `18450` in the first invoice scenario. Leave its `expect` line alone. Run `scenario` on the copied invoice application. The guard now returns `Apply(QueueReview)`, so the previous expectation fails at `expect` with `ST201`. Restore the original amount.

The `approved` flag represents one input. `Apply` means the guard selected a proposed operation. Only the protected writer can commit the effect after checking the caller, current grant, exact arguments, expiry and prior use.

A scenario observes a decision. Only the destination can confirm that a write occurred.

## 3. Read the constraint

Open [finance.stane](../../examples/controls/finance.stane). A **constraint** names a rule you can use in a condition.

```stane
pub constraint InvoiceAmount {
    minimum 1
    maximum 500000
    must equal recordedPence
}
```

The range includes both endpoints, from £0.01 to £5,000. The proposed £184.51 falls inside it. The final clause still rejects that amount because the ledger says £184.50. In a guard, `must equal` looks up an integer field on the trusted facts. Adding a field with the same name to the request cannot supply that evidence.

A constraint with just a minimum or maximum also works in a pure function. Use `satisfies` to get a Boolean result. The [laptop example](../../examples/controls/equipment.stane) checks the 30-day cap first, then checks availability. The [release example](../../examples/controls/rollout.stane) checks both the cap and the exact reviewed percentage.

```text
cargo run --quiet --locked --offline -- scenario examples/controls/equipment.stane
cargo run --quiet --locked --offline -- scenario examples/controls/rollout.stane
```

## 4. Share a check across applications

The finance library exports the following guard. Its first failed requirement determines the reason.

```stane
pub guard MatchLedger {
    request { proposedPence: Int }
    facts { recordedPence: Int, duplicate: Bool }

    require not duplicate else Reject(Duplicate)
    require proposedPence satisfies InvoiceAmount
        else Reject(InvalidAmount)
}
```

The invoice and expense applications both declare `import finance::{MatchLedger}` and call `use MatchLedger` inside their own guards. Each application must supply the declared fields from the correct records and declare both rejection reasons.

| Application | Trusted register | Operation | Expiry |
| --- | --- | --- | --- |
| Invoice | `FinanceRegister` | `QueueReview` | 60 seconds |
| Expense | `ExpenseRegister` | `QueueExpense` | 45 seconds |

The [expense guard](../../examples/controls/expenses.stane) adds a cost-centre check and a receipt requirement. A duplicate expense with a missing receipt returns `Reject(Duplicate)` because the shared check runs first.

```text
cargo run --quiet --locked --offline -- scenario examples/controls/expenses.stane
cargo run --quiet --locked --offline -- inspect examples/controls/invoice.stane
cargo run --quiet --locked --offline -- test examples/controls
```

A library may hold or reject a proposal. The application chooses the register, operation, destination and expiry. Declaring `from FinanceRegister` names the source the operator must provide. The declaration creates no register and cannot verify the truth of its contents.

## 5. Change the rule safely

In a scratch copy, lower `maximum 500000` in `finance.stane` to `maximum 10000`. The cap is now £100. Both dependent applications should report `ST141` because their locks contain the previously reviewed library. Review the edit before updating each lock. If you copied the directory to a new path, adjust the paths below.

```text
cargo run --quiet --locked --offline -- lock examples/controls/invoice.stane
cargo run --quiet --locked --offline -- lock examples/controls/expenses.stane
cargo run --quiet --locked --offline -- scenario examples/controls
```

The £184.50 invoice now exceeds the cap. Its matching scenario should fail. The £38.40 expense stays within the cap. Restore the original library and lock files in your scratch copy and run the scenarios again.

For a multi-file guard, the Linux writer requires a verified dependency lock, at least one scenario in the application itself and a passing test suite. Installation preserves the reviewed application and imports together. Editing a working copy cannot change an installed rule.

**Next lesson.** [Mark sensitive fields](guards.md) and learn when a one-time check is useful. Scenarios for that kind of guard include a simulated `passed true` or `passed false` after `approved`. Keep private readings out of fixtures.

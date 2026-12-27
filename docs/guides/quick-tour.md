# Three ways to write Stane

[Learning path](README.md) · [Run your first scenario](controls.md) · [Language reference](../SPECIFICATION.md)

Run these examples from the repository root with Rust 1.89 or later. Each example answers a different question. None connects to a live service.

## Can the agent close this case?

The [case guard](../../examples/guards/close.stane) compares the proposed resolution with the reviewed text in a case register. It stops on the first failed check. Open tasks put the case on hold even if someone has already approved closure.

```stane
guard CloseCase(request: Args) {
    facts evidence: Facts from CaseRegister
    require open else Reject(AlreadyClosed)
    require nonempty(resolution) and resolution is reviewedResolution else Reject(DifferentResolution)
    require outstandingTasks is 0 else Hold(UnfinishedWork)
    hold if not approved { reason NeedsApproval }

    permit CloseCase on localQueue once expires 60s
    audit DecisionRecord
}
```

```text
cargo run --quiet --locked --offline -- test examples/guards/close.stane
```

The decision names a single operation. A protected writer separately checks whether the caller can perform it, whether the approval still applies and whether it has already been used. The guard names the register. Its operator supplies the evidence.

## Make a decision without calling a tool

The [routing example](../../tests/fixtures/decisions/invoice.stane) sends a verified invoice for review if its amount exceeds 5,000 units. This example returns a value and has no writer.

```stane
stane "next"

// Synthetic invoice routing. The result never moves money.
type Invoice { reference: Text, amount: Int, verified: Bool }
enum Decision { Approve, HumanReview, Reject }

fn evaluate(invoice: Invoice) -> Decision {
    if not invoice.verified or invoice.amount is at most 0 or invoice.reference is "" {
        return Decision.Reject
    }
    if invoice.amount is above 5000 {
        return Decision.HumanReview
    }
    return Decision.Approve
}

workflow Decide(invoice: Invoice) -> Decision {
    return evaluate(invoice)
}

test "Unverified invoices are rejected" {
    let invoice = new Invoice { reference: "INV-001", amount: 250, verified: false }
    assert Decide(invoice) is Decision.Reject
}
```

```text
cargo run --quiet --locked --offline -- test tests/fixtures/decisions/invoice.stane
cargo run --quiet --locked --offline -- eval tests/fixtures/decisions/invoice.stane Decide tests/fixtures/decisions/invoice.txt
```

The supplied [input](../../tests/fixtures/decisions/invoice.txt) returns `Decision.Approve`. In a scratch copy, change `5000` to `5001` and pass its path to `eval`. Expect `Decision.HumanReview`. For a rule that compares two independent amounts, try the [one-penny invoice](controls.md).

## Does the total add up?

An agent quotes £9.01 for two fees of £7.50 and £1.50. The [fee calculator](../../examples/syntax/braces.stane) uses integer pence. It rejects negative fees and limits the loop to 100 iterations.

```stane
stane "next"

// Check a quote in pence
fn total(fees: List<Int>) -> Int {
    var sum = 0
    for fee in fees limit 100 {
        assert fee >= 0
        set sum = sum + fee
    }
    return sum
}

test "a penny too high" {
    let due = total([750, 150])
    assert due == 900 && due != 901
}
```

```text
cargo run --quiet --locked --offline -- test examples/syntax/braces.stane
```

The test passes because the total is 900 pence. Change `900` to `901` in a scratch copy of the assertion and rerun the test to see it fail.

Continue with [functions and loops](fundamentals.md) or [typed decisions](types.md).

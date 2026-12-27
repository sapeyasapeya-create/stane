# Keep a quote stable while two checks read it

[Learning path](README.md) · [Variables and arithmetic](fundamentals.md) · [Complete example](../../examples/borrowing/quote.stane)

A supplier quotes £47.50 for equipment. Delivery costs £2.50. Before adding delivery to the total, check that the items match the quote and that the final cost fits a £50 budget. Both checks need the same starting total.

Ordinary local values clean up automatically when their block ends. Use `borrow total as view` when you want the compiler to prevent changes to `total` until you explicitly `release view`. You can do this in a pure function, a pure workflow or a native test.

## Run the example

From the repository root with Rust 1.89 or newer, run this offline test. All amounts are synthetic and expressed in whole pence.

```text
cargo run --locked --offline -- test examples/borrowing/quote.stane
```

Expect `Stane tests: 1 passed, 0 failed`. The test checks that 4,750p plus 250p reaches the budget exactly.

```stane
stane "next"

fn deliveredPence(itemsPence: Int, quotedPence: Int) -> Int {
    assert itemsPence is at least 0
    let delivery = 250
    var total = itemsPence

    borrow total as quoteView
    borrow total as budgetView
    let matchesQuote = quoteView is quotedPence
    let withinBudget = budgetView + delivery is at most 5000
    release quoteView
    release budgetView

    assert matchesQuote and withinBudget
    set total = total + delivery
    return total
}

test "delivery brings the quote exactly to the budget" {
    assert deliveredPence(4750, 4750) is 5000
}
```

The two views read the same `total`. Releasing `quoteView` leaves `budgetView` active, so `set total` must wait for both releases. The comparisons produce ordinary, owned Boolean values. The immutable `let` bindings keep those answers available after the views are gone. No permission to access the original variable can escape through a computed result.

## Try a mistake

In a copy of [quote.stane](../../examples/borrowing/quote.stane), move `set total = total + delivery` just above `release budgetView`. Run the test command with the copy's path. Expect `ST184` during compilation. The second view is still active even though the budget calculation has finished. Move the assignment back after both releases and the assertion, then rerun the test.

## Follow each path through a block

Release a view created in a block before leaving that block, including on early returns. An inner branch can release a view borrowed in a parent block if every path that continues agrees on which views remain active.

| Diagnostic | What to check |
| --- | --- |
| `ST183` | A return leaves a view active, or a block ends with a view it created still active. Release it on every exit. |
| `ST184` | A write would change a borrowed value, or a borrow targets another view. Borrow the original value for each reader and release every reader before writing. |
| `ST185` | Continuing branches disagree about an inherited view, or a loop consumes one and can reach the next iteration. Move the release after the branch or loop, or borrow and release inside each iteration. |
| `ST186` | A release names an invalid view or repeats a previous release. Release each active view once per path. |

Stane checks local read permissions at compile time, while Rust automatically runs `Drop` for host values that implement it and the protected writer's read loans coordinate access to an agent's target at runtime.

# Check a proposed bill in Stane

[Learning path](README.md) · [Language reference](../SPECIFICATION.md#language-fundamentals) · [Executable grammar](../grammar/program.ebnf)

An agent has added up ticket orders. It says three tickets at £2.50 and two at £0.75 cost £9.01. How would you check the answer without asking a second model?

Use Rust 1.89 or newer and work from the repository root. Both examples run offline with synthetic data. No model or server is required.

## 1. Recalculate the total

Here is the complete [ticket calculator](../../tests/fixtures/apps/fees/main.stane). Stane uses whole pence so that every comparison is exact within the range of an `Int`.

```stane
stane "next"

type Order { unitPence: Int, count: Int }

fn price(order: Order) -> Int {
    assert order.unitPence >= 0 && order.count > 0
    return order.unitPence * order.count
}

fn main(orders: List<Order>) -> Int {
    var total = 0
    for order in orders limit 100 {
        set total = total + price(order)
    }
    return total
}

test "an admitted guest can have a free ticket" {
    let pass = new Order { unitPence: 0, count: 1 }
    assert main([pass]) == 0
}
```

Read the two functions from the top. `price` checks one row before multiplying. `main` starts at zero and adds each price to a running total. Only `var` creates a binding you can change. The compiler rejects an attempt to change a `let`, a parameter or the current `order`.

The [order file](../../tests/fixtures/apps/fees/orders.txt) contains two records.

```input
[
    new Order { unitPence: 250, count: 3 },
    new Order { unitPence: 75, count: 2 }
]
```

```sh
cargo run --locked --offline -- check tests/fixtures/apps/fees/main.stane
cargo run --locked --offline -- eval tests/fixtures/apps/fees/main.stane main tests/fixtures/apps/fees/orders.txt
cargo run --locked --offline -- test tests/fixtures/apps/fees
```

Expect `900` pence. The agent's answer is a penny too high. The final command runs the built-in test that verifies a free ticket costs zero.

## 2. Break the calculation deliberately

Make a scratch copy of the program or input, then use that path with `eval`. Make one edit at a time.

| Edit | Expected result | Why it matters |
| --- | --- | --- |
| Change `var total` to `let total` | Compilation stops at the assignment | Every place that can change state starts with a visible declaration. |
| Set the first `count` to `0` | `ST201` at the assertion | The input has the correct type, but it breaks the rule for an order. |
| Set the first `unitPence` to `9223372036854775807` | `ST202` at `*` | The evaluator stops on overflow. |
| Change `limit 100` to `limit 1` | `ST203` before the first iteration | The program cannot return a total for only part of the input. |
| Replace the entire order file with `[]` | `0` | The function signature supplies the element type of the empty list. |

Try combining the zero count with `limit 1`. The two-row input exceeds the limit, so the loop stops before `price` sees an invalid count. The evaluation budget also applies to nested loops. A limit is an upper bound, never a promise that all work will fit.

## 3. Decide whether to proceed

A calculation can succeed while the agent's proposal is wrong. The [batch review](../../tests/fixtures/programs/review-batch/check.stane) returns a named decision. It checks the proposed price for each line and remembers whether any line still needs verification.

```sh
cargo run --locked --offline -- test tests/fixtures/programs/review-batch
cargo run --locked --offline -- eval tests/fixtures/programs/review-batch/check.stane evaluate tests/fixtures/programs/review-batch/input.txt
```

Open [the sample batch](../../tests/fixtures/programs/review-batch/input.txt). The first line needs review. The second claims that two items at 75p cost 151p. If the program immediately returned `Hold` for the first line, it would miss the later error.

| Input change | Decision |
| --- | --- |
| Keep the sample | `Decision.Reject` |
| Correct `151` to `150` | `Decision.Hold` |
| Keep that correction and set the first `verified` to `true` | `Decision.Accept` |
| Supply `[]` | `Decision.Reject` |

These are synthetic input files. In a real integration the host must fetch rates and review status independently. Letting the agent supply its own evidence would defeat the check. `Accept` is a value and cannot grant permission to write.

## 4. Read the syntax

Use [the short fee check](../../examples/syntax/braces.stane) to see the same rule with a list of amounts. Run `cargo run --locked --offline -- test examples/syntax`. The test checks that 750p and 150p add up to 900p and that the agent’s quote of 901p is wrong.

Read the [fee example](../../examples/syntax/braces.stane) one line at a time.

| Code | What it means |
| --- | --- |
| `fn total(fees: List<Int>) -> Int` | Take a list of whole numbers and return one whole number. |
| `var sum = 0` | Start a running total that can change. |
| `for fee in fees limit 100 { ... }` | First check the list length, then process each item in the block. |
| `assert fee >= 0` | Stop if an amount is negative. |
| `set sum = sum + fee` | Update the existing variable. |
| `let due = total([750, 150])` | Call the function and bind the answer to an immutable name. |
| `// Check a quote in pence` | Ignore the rest of the line as a comment. |

Braces mark the start and end of each block. A single `/` divides integers and truncates the result towards zero. For example, `9 / 2` gives `4`, `-7 / 3` gives `-2` and `-7 % 3` gives `-1`.

**Next** · [Return a decision with a reason](types.md). Use nested data, handle a missing value and distinguish two kinds of failure.

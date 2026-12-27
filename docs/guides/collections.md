# Count a grid of readings

[Learning path](README.md) · [Complete program](../../examples/collections/grid.stane) · [Input](../../examples/collections/input.txt)

A device sends three rows of readings. The first row is empty. We want the number of readings and the first reading from any non-empty row.

## Run the example

From the repository root, run the three tests, then read the sample data.

```sh
cargo run --quiet --locked --offline -- test examples/collections
cargo run --quiet --locked --offline -- eval examples/collections/grid.stane summarise examples/collections/input.txt
```

```output
new Summary { count: 3, first: Ok(7) }
```

## Read the type

```stane
type Batch<T> { rows: List<List<T>> }
type Summary<T, E> { count: Int, first: Result<T, E> }
enum Issue { Empty }
```

The letter `T` stands for an element type. The same definition gives us `Batch<Int>` for readings or `Batch<Text>` for place names. Each row can be a different length. The compiler checks every element, including the last one. An empty row is legal because the surrounding type already specifies the element type.

In program code, write `new Batch<Int> { rows: [[], [7, 8], [9]] }`. In an input file, write `new Batch { rows: [[], [7, 8], [9]] }`. The selected function supplies the type arguments for data. The caller cannot select a different type or put instructions in the input.

## Decide what to do with missing data

Copy the input to `empty.txt` and replace its contents with `new Batch { rows: [[], []] }`.

```sh
cargo run --quiet --locked --offline -- eval examples/collections/grid.stane summarise empty.txt
cargo run --quiet --locked --offline -- eval examples/collections/grid.stane first_or_zero empty.txt
```

The first call gives `new Summary { count: 0, first: Err(Issue.Empty) }`. The second gives `0`. Here is the function that chose the default.

```stane
fn first_or_zero(batch: Batch<Int>) -> Int {
    return recover(summarise(batch).first, 0)
}
```

Use `recover(value, fallback)` for an explicit `None` or `Err` when a default has a clear meaning. Only that branch evaluates the fallback. Use `match` to preserve a reason, especially when an approval is missing. Never turn missing approval into permission.

Replace the last row with `[false]` and repeat the second call. The input fails before the function runs. A failed assertion, arithmetic fault or loop over its limit also stops evaluation. [See the negative tests](../../tests/collections.rs).

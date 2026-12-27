# Return a decision with a reason

[Learning path](README.md) · [Language fundamentals](fundamentals.md) · [Test a decision](test-decisions.md)

An agent drafts a staff notice. If there is no review yet, someone needs to check it. If the agent changes a reviewed message, the old approval no longer applies. A single `false` would leave the caller guessing which problem to fix.

These three programs run offline from the repository root with Rust 1.89 or newer. Each `eval` command calls a pure function named `main` with one Stane literal from a text file. No model, service or credentials are needed.

## 1. Check the exact post an agent proposed

The [notice check](../../examples/types/agent-review/main.stane) puts two records inside a `Review`. The proposal is always present. The approved copy may be missing, so its type is `Option<Post>`. Declare `Post` first so Stane knows what the fields mean.

```stane
stane "next"

type Post { board: Text, message: Text }
type Review { proposal: Post, approved: Option<Post> }
enum Reason { WrongBoard, BlankMessage, MissingReview, ChangedPost }
enum Decision { Accept, Hold(Reason), Reject(Reason) }

fn main(review: Review) -> Decision {
    if review.proposal.board != "staff" {
        return Decision.Reject(Reason.WrongBoard)
    }
    if !nonempty(review.proposal.message) {
        return Decision.Reject(Reason.BlankMessage)
    }
    match review.approved {
        None => { return Decision.Hold(Reason.MissingReview) }
        Some(post) => {
            if post != review.proposal {
                return Decision.Reject(Reason.ChangedPost)
            }
            return Decision.Accept
        }
    }
}

test "changing the message invalidates the review" {
    let saved = new Post { board: "staff", message: "Open at 9" }
    let edit = new Post { board: "staff", message: "Open at 8" }
    let check = new Review { proposal: edit, approved: Some(saved) }
    match main(check) {
        Decision.Accept => { assert false }
        Decision.Hold(pending) => { assert false }
        Decision.Reject(reason) => { assert reason == Reason.ChangedPost }
    }
}
```

[Input](../../examples/types/agent-review/input.txt)

```input
new Review {
    proposal: new Post { board: "staff", message: "Open at 9" },
    approved: None
}
```

```sh
cargo run --locked --offline -- eval examples/types/agent-review/main.stane main examples/types/agent-review/input.txt
```

```output
Decision.Hold(Reason.MissingReview)
```

Read `review.proposal.board` from left to right. The first two checks reject a post on the wrong board or a blank message, even if someone approved it. The `match` then handles both possibilities for the saved copy.

- `None` means there is no approved copy. Write `approved: None` explicitly. Omitting the field or writing `null` makes the input invalid.
- `Some(post)` gives the saved copy the local name `post`. Comparing the two records checks both the board and the message.

Try replacing `None` in a copy of the input with `Some(new Post { board: "staff", message: "Open at 9" })`. Pass the copy's path to `eval`. Expect `Decision.Accept`. Change only the proposal to `"Open at 8"` and expect `Decision.Reject(Reason.ChangedPost)`.

The test shows how a caller can read the reason. `Decision.Accept` carries no data. Each of the other cases carries one `Reason` and needs one binding, even when the test ignores it. Every case needs an arm. Try deleting the `Decision.Hold(pending)` line in a scratch copy and running `check` on it.

**Trust boundary.** The sample file supplies both records for convenience. In a live system the host must get the approved copy independently and tie it to the correct request and reviewer. The agent must have no way to substitute its own evidence. This function only returns a value. It cannot authenticate the reviewer, spend an approval or publish the notice.

## 2. Find the next reservation for a library book

The [library queue](../../examples/types/book-queue/main.stane) holds a list of records. An empty queue is a normal result, so the function returns an optional reservation code.

```stane
stane "next"

type Reservation { code: Text }
type Queue { reservations: List<Reservation> }

fn main(queue: Queue) -> Option<Text> {
    match at(queue.reservations, 0) {
        Some(first) => { return Some(first.code) }
        None => { return None }
    }
}

test "an empty queue has no next reservation" {
    let empty: Option<Text> = None
    assert main(new Queue { reservations: [] }) == empty
}
```

[Input](../../examples/types/book-queue/input.txt)

```input
new Queue {
    reservations: [
        new Reservation { code: "B-16" },
        new Reservation { code: "B-22" }
    ]
}
```

```sh
cargo run --locked --offline -- eval examples/types/book-queue/main.stane main examples/types/book-queue/input.txt
```

```output
Some("B-16")
```

`at` counts from zero. The first element is a `Reservation`, so `at` returns an `Option<Reservation>`. The `Some` arm extracts the code and wraps it in `Some` again because `main` returns `Option<Text>`. Replace the list with `[]` and the result is `None`.

Notice the type on `let empty: Option<Text> = None`. A bare `None` cannot tell the compiler which type is missing. A field, parameter, return type or explicit annotation supplies that information.

## 3. Validate a retry setting

The [retry setting](../../examples/types/retry-count/main.stane) accepts a whole number from zero to three. The caller needs to distinguish malformed text from a valid integer outside the allowed range. Use `Result<Int, Problem>` to say what success and failure each carry.

```stane
stane "next"

enum Problem { Invalid, OutOfRange }

fn main(raw: Text) -> Result<Int, Problem> {
    match parse_int(trim(raw)) {
        None => { return Err(Problem.Invalid) }
        Some(count) => {
            if count < 0 || count > 3 {
                return Err(Problem.OutOfRange)
            }
            return Ok(count)
        }
    }
}

test "zero explicitly disables retries" {
    match main("0") {
        Ok(count) => { assert count == 0 }
        Err(problem) => { assert false }
    }
}
```

[Input](../../examples/types/retry-count/input.txt)

```input
" 3 "
```

```sh
cargo run --locked --offline -- eval examples/types/retry-count/main.stane main examples/types/retry-count/input.txt
```

```output
Ok(3)
```

The quotes in the input matter. `main` expects `Text`. The call to `trim` removes surrounding spaces, tabs and line breaks before `parse_int` tries to read a whole number.

| Input file contents | Output | Meaning |
| --- | --- | --- |
| `"0"` | `Ok(0)` | Disable retries. |
| `"1.5"` | `Err(Problem.Invalid)` | Supply a whole number. |
| `"4"` | `Err(Problem.OutOfRange)` | Choose a value from zero to three. |
| `3` | Input error | The caller supplied an integer where text was required. |

Like `None`, `Ok` and `Err` need a known type. Returning them directly works because `main` declares both sides of the result. To inspect the value in a test, match both cases as above. To store an expected error, write `let expected: Result<Int, Problem> = Err(Problem.Invalid)`.

## Run the three tests

```sh
cargo run --locked --offline -- test examples/types/agent-review examples/types/book-queue examples/types/retry-count
```

Expect `3 passed, 0 failed`. Each test runs a different input from the one in its example file. Try changing the retry check from `count < 0` to `count <= 0` in a scratch copy. The sample still returns `Ok(3)`, but the zero-retry test catches the mistake.

You can also name that range. In a scratch copy, add `constraint RetryCount { minimum 0 maximum 3 }` above `main` and replace `count < 0 || count > 3` with `not count satisfies RetryCount`. Repeat the test and try the four inputs above. Both endpoints still count as valid.

## 4. Check a batch with an optional limit

The [batch program](../../examples/syntax/batch.stane) counts the items in a nested record with `len(r.batch.items)`. The `None` branch reports a missing limit. The `Some(limit)` branch checks the count and returns it with either outcome.

```sh
cargo run --locked --offline -- eval examples/syntax/batch.stane check examples/syntax/batch.txt
cargo run --locked --offline -- test examples/syntax/batch.stane
```

Try each limit in a copy of the [input](../../examples/syntax/batch.txt). Keep all three items and point `eval` at the copy.

| Limit | Result | Meaning |
| --- | --- | --- |
| `None` | `Err(Problem.NoLimit)` | Ask the operator for a limit. |
| `Some(2)` | `Err(Problem.TooMany(3))` | The request contains three items. |
| `Some(3)` | `Ok(3)` | The batch fits exactly. |

This is a pure check. For a real workflow, keep the limit under the operator's control. A caller that supplies its own limit could simply increase it.

An `Err` is an ordinary typed return value. The program ran successfully, so `eval` prints it and exits 0. Check the returned case before taking any action. A failed assertion, an arithmetic fault or malformed input stops evaluation instead. There is no automatic recovery or retry.

**Next** · [Share a module](modules.md) or [check a range against trusted facts](controls.md#3-read-the-constraint).

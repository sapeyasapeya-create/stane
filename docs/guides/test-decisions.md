# Test every decision with an exhaustive match

[Learning path](README.md) · [Previous lesson](decisions.md)

The running club wants to offer another quiz attempt to volunteers whose request is on hold. Which other decisions should trigger an invitation?

Keep `stane-demo-lesson/case.txt` from [the previous lesson](decisions.md). It contains `new Case { score: 80, ready: true }`. Replace `stane-demo-lesson/decide.stane` with the complete program below.

```stane
stane "next"

type Case { score: Int, ready: Bool }
enum Choice { Allow, Hold, Deny }

fn qualifies(score: Int) -> Bool {
    return score >= 80
}

fn choose(c: Case) -> Choice {
    if !c.ready {
        return Choice.Deny
    } else {
        if qualifies(c.score) {
            return Choice.Allow
        }
    }
    return Choice.Hold
}

fn offerRetry(choice: Choice) -> Bool {
    match choice {
        Choice.Allow => { return false }
        Choice.Hold => { return true }
        Choice.Deny => { return false }
    }
}

workflow Decide(c: Case) -> Choice {
    return choose(c)
}

test "a qualifying volunteer needs no retry" {
    let c = new Case { score: 80, ready: true }
    assert Decide(c) == Choice.Allow
    assert !offerRetry(Decide(c))
}

test "offer a retry below the threshold" {
    let c = new Case { score: 79, ready: true }
    assert Decide(c) == Choice.Hold
    assert offerRetry(Decide(c))
}

test "a closed session offers no retry" {
    let c = new Case { score: 100, ready: false }
    assert Decide(c) == Choice.Deny
    assert !offerRetry(Decide(c))
}
```

`match` selects the arm for the value it receives. An exhaustive match covers every member of `Choice`. Here only `Choice.Hold` returns `true`. The function answers a question. It sends no invitations.

Each `test` creates its own record. The first assertion checks the decision. The second checks what the club would do with it. Editing `case.txt` changes the example you evaluate and leaves these tests intact.

## See two different failures

Run all three commands from the repository root. Expect `Choice.Allow` from `eval` and three passing tests.

```sh
cargo run --locked --offline -- check stane-demo-lesson/decide.stane
cargo run --locked --offline -- eval stane-demo-lesson/decide.stane Decide stane-demo-lesson/case.txt
cargo run --locked --offline -- test stane-demo-lesson/decide.stane
```

1. Delete the `Choice.Deny` arm. Run `check`. Stane rejects the incomplete match even though the example record returns `Choice.Allow` in the working program. Restore the missing arm.
2. Change the `Choice.Hold` arm to return `false`. Run `check` and `test`. Every choice still has an arm, so the check succeeds. The second test catches the missed invitation. Restore `true` and run the tests again.

The `test` command exits with 0 when every test passes, 1 when a test fails and 2 for an invalid program or a file with no tests.

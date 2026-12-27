# Make a decision with functions and enums

[Learning path](README.md) · [Previous lesson](add-an-agent.md) · [Next lesson](test-decisions.md)

The running club has a quiz for volunteers who want to lead a hill session. A volunteer scores exactly 80. Can they lead?

The club uses a made-up rule for this exercise. If the session is closed, decline the request whatever the score. If the session is ready, a score of 80 or more qualifies. A lower score goes on hold for another attempt.

## Write the rule once

Work from the repository root. Create `stane-demo-lesson` if you haven't already. Save this program as `stane-demo-lesson/decide.stane`.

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

workflow Decide(c: Case) -> Choice {
    return choose(c)
}

test "exactly 80 qualifies" {
    let c = new Case { score: 80, ready: true }
    assert Decide(c) == Choice.Allow
}

test "79 leaves the request on hold" {
    let c = new Case { score: 79, ready: true }
    assert Decide(c) == Choice.Hold
}

test "a closed session takes priority" {
    let c = new Case { score: 100, ready: false }
    assert Decide(c) == Choice.Deny
}
```

`fn` defines a reusable function. Read `qualifies` as “take a whole number and return true or false”. The arrow gives the return type. `choose` uses that function only when the session is ready. The `!` reverses a Boolean, so `!c.ready` means the session is closed.

`enum` gives a name to a fixed set of choices. Every successful call to `Decide` returns one of those three values. This workflow calls no tool and makes no booking.

## Try the boundary

Save this single record as `stane-demo-lesson/case.txt`.

```input
new Case { score: 80, ready: true }
```

Check the source, evaluate the record and run the three tests.

```sh
cargo run --locked --offline -- check stane-demo-lesson/decide.stane
cargo run --locked --offline -- eval stane-demo-lesson/decide.stane Decide stane-demo-lesson/case.txt
cargo run --locked --offline -- test stane-demo-lesson/decide.stane
```

Expect `Choice.Allow` from `eval` and three passing tests. All three commands should exit with code 0.

**Break the rule.** Change `score >= 80` to `score > 80` and repeat the commands. The program still passes `check`. The same record now returns `Choice.Hold` and the first test fails with exit code 1. Restore `>=` before continuing.

**Next** · [Test every decision with an exhaustive match](test-decisions.md)

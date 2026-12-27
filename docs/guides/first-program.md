# 1 · Write your first Stane program

[Learning path](README.md) · [Next lesson](add-an-agent.md)

A running club wants to announce a hill session to its members. The booking record includes the organiser's email. The notice needs only a title, a reference and a board. **Can you tell which details will leave the workflow just by reading the code?**

In this lesson you will write a program, try to send the wrong notice and inspect the file the tool actually creates. All data is fictional. Nothing is posted online.

## Start in the repository root

Use Rust 1.89 or newer with Cargo. Run `cargo --version` to check your installation. Create a folder called `stane-demo-lesson` in the repository root. Save the four files below there as plain UTF-8 text. Keep your terminal in the repository root.

### 1. Create `club.stane`

```stane
stane "next"

type Run { code: Text, title: Text, places: Int, contact: Text }
type Notice { code: Text, board: Text, title: Text }

tool Post(note: Notice) -> Receipt = managed("club/post")
    key code category board {
    requires note.board == "members"
    requires note.title != ""
}

workflow Announce(event: Run) -> Receipt {
    policy ClubBoard
    allow { Post }
    budget { calls 1 input 2048 output 128 }

    assert event.places > 0
    let notice = new Notice {
        code: event.code, board: "members", title: event.title
    }
    let sent = perform Post(notice)
    return sent
}
```

Read the program from the bottom up. `perform Post(notice)` is the only line that requests a write. Follow `notice` back to its constructor. There is no `contact` field on `Notice`. The tool can receive only the three fields you chose. It still matters what you put in those fields. Stane cannot infer that a title contains private information.

`assert` stops the workflow when a condition is false. `requires` belongs to the tool, so it applies to every workflow using that tool. The budget permits one request. `Receipt` is the host's result for that request.

Check the program before creating anything.

```sh
cargo run --locked --offline -- syntax stane-demo-lesson/club.stane
```

**Experiment.** Replace `Post(notice)` with `Post(event)` and repeat the check. You should see `ST120` because `Post` expects a `Notice`. Restore `Post(notice)` before continuing.

### 2. Create `policy.stane`

The club's policy names the action it permits. `"club/post"` in the program supplies destination `club` and operation `post`. `key code category board` tells the broker where to find the reference and category.

```stane
stane "next"

policy ClubBoard {
    revision 1
    resource reference matches "RUN-###"
    read shared
    write exclusive
    approval once
    on unknown hold

    requires principal == "client"
    requires destination == "club"
    requires operation == "post"
    requires category == "members"
    requires review == category
}
```

The three `#` characters stand for three digits. The policy can permit many references. An individual approval covers just one exact action.

### 3. Create `approved.txt`

For this exercise, play the role of the club secretary. Authorise one specific title on the members' board. In a real deployment, a separate trusted party would control the approval and evidence.

```stane
approve Announce Post new Notice {
    code: "RUN-042", board: "members", title: "Hill session"
} review "members"
```

### 4. Create `event.txt`

Now play the caller. Supply the event details. The input format accepts literal data only.

```stane
new Run {
    code: "RUN-042", title: "Hill session",
    places: 5, contact: "organiser@example.test"
}
```

## Make the wrong request first

Initialise the workspace once. The command creates `lab`. Leave that directory absent until this step.

```sh
cargo run --locked --offline -- init-tools stane-demo-lesson/club.stane stane-demo-lesson/policy.stane stane-demo-lesson/approved.txt stane-demo-lesson/lab
```

In `event.txt` change only the title to `"Extra session"`. Run the workflow.

```sh
cargo run --locked --offline -- run stane-demo-lesson/club.stane stane-demo-lesson/lab Announce stane-demo-lesson/event.txt
```

Expect `Post -> Denied(ApprovalMismatch)`. The policy allows a members' notice, but the secretary approved a different title. Check that `stane-demo-lesson/lab/outbox/attempts` is empty. The denial intentionally returns exit code 3.

Restore `"Hill session"`. Change `places: 5` to `places: 0` and repeat the run. This time `AssertionFailed` stops the workflow before it calls the broker.

## Inspect the successful write

Change `places` back to `5` and run the same command. Expect `Post -> Created`. Open `stane-demo-lesson/lab/outbox/RUN-042`.

```text
Announce Post club/post
new Notice { board: "members", code: "RUN-042", title: "Hill session" }
```

The contact address stayed out of the file. Repeat the command once more and expect `AlreadyUsed`. The attempts file should still contain exactly one line. The outbox is a local exercise. Anyone with write access to the workspace can alter its controls.

**Next** · [Add a typed agent without changing the Rust runtime](add-an-agent.md)

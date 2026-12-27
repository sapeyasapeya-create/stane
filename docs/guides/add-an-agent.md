# 2 · Give an agent just enough information

[Learning path](README.md) · [Previous lesson](first-program.md)

The running club wants a steward to check whether a session is open. The steward needs the number of places. Should it see the title, organiser's email or posting approval?

Keep the four files and workspace from [lesson one](first-program.md). The new program uses the same policy, expected notice and input. Restore the title `"Hill session"` and `places: 5` in `event.txt`.

## Narrow the handoff

Save this as `stane-demo-lesson/steward.stane`.

```stane
stane "next"

type Run { code: Text, title: Text, places: Int, contact: Text }
type Notice { code: Text, board: Text, title: Text }
type Capacity { places: Int }
type Verdict { open: Bool }

agent Steward(seats: Capacity) -> Verdict {
    return new Verdict { open: seats.places > 0 }
}

tool Post(note: Notice) -> Receipt = managed("club/post")
    key code category board {
    requires note.board == "members"
    requires note.title != ""
}

workflow Announce(event: Run) -> Receipt {
    policy ClubBoard
    allow { Steward.ask, Post }
    budget { calls 2 input 2048 output 128 }

    let capacity = new Capacity { places: event.places }
    let decision = ask Steward<Verdict>(capacity)
    assert decision.open

    let notice = new Notice {
        code: event.code, board: "members", title: event.title
    }
    let sent = perform Post(notice)
    return sent
}
```

The new program gives the steward a `Capacity` and expects a `Verdict`. It also gives the workflow permission to ask and increases the call budget to two. The steward is a deterministic Stane function. No model download or external service is involved.

| Reader | Values available in the program |
| --- | --- |
| Workflow | Event code, title, places and organiser contact |
| Steward | Places |
| Post | Event code, board and title |

Try referencing `seats.contact` inside the agent. The compiler rejects that field. Restore the working version before proceeding.

## Test a source change

Run the new program against the previous workspace.

```sh
cargo run --locked --offline -- run stane-demo-lesson/steward.stane stane-demo-lesson/lab Announce stane-demo-lesson/event.txt
```

Expect `WorkflowMismatch` before the steward runs. Even though the outgoing notice looks identical, the operator deployed different code. The lab compares exact source bytes, including comments and line endings.

Review the new source and create a fresh practice workspace. This simulates a separate deployment. It is not a way to recover a spent approval in a real service.

```sh
cargo run --locked --offline -- init-tools stane-demo-lesson/steward.stane stane-demo-lesson/policy.stane stane-demo-lesson/approved.txt stane-demo-lesson/lab-two
cargo run --locked --offline -- run stane-demo-lesson/steward.stane stane-demo-lesson/lab-two Announce stane-demo-lesson/event.txt
```

```text
Steward -> new Verdict { open: true }
Post -> Created
```

## What if the steward is wrong?

Change the event title to `"Extra session"`, leaving the five places available. Repeat only the last command. The steward will still say `open: true`. The broker will refuse the changed notice. A positive verdict cannot approve a title.

There is an important limit. The program currently trusts the caller's count of available places. If you need to prevent announcements of full sessions, read the count from a trusted booking system and check it again at the point of change. A correct expression over a false input can still produce a bad decision.

**Try next** · [Two agents reviewing a build](../../tests/fixtures/programs/build/module.stane) · [Two invoice workflows in one file](../../tests/fixtures/programs/invoices/module.stane) · How a cloud workflow could call Stane

//! Offline task conformance. The recording adapter observes the actual
//! boundary, including whether a later call happened after an invalid reply.
use stane::program::Schema;
use stane::tasks::{compile, Adapter, Request};
use std::io::{self, Write};
use std::process::Command;

const TRIAGE: &str = include_str!("../examples/tasks/triage.stane");
const ESTIMATE: &str = include_str!("../examples/tasks/estimate.stane");
const FIRST: &[u8] = b"new Proposal { score: 92, label: Label.Bug }";
const SECOND: &[u8] = b"new Review { agrees: true }";
const ISSUE: &[u8] = br#""A new issue""#;

struct Recorder<'a> {
    replies: Vec<&'a [u8]>,
    calls: Vec<(String, String, usize)>,
    missing: Option<&'a str>,
}

impl<'a> Recorder<'a> {
    fn new(replies: Vec<&'a [u8]>) -> Self {
        Self { replies, calls: Vec::new(), missing: None }
    }
}

impl Adapter for Recorder<'_> {
    fn supports(&self, agent: &str, input: &Schema, output: &Schema) -> bool {
        if Some(agent) == self.missing { return false; }
        match (agent, input, output) {
            ("Reader", Schema::Text, Schema::Record { name, .. }) => name == "Proposal",
            ("Checker", Schema::Record { name: a, .. }, Schema::Record { name: b, .. }) =>
                a == "Proposal" && b == "Review",
            ("Echo", Schema::Text, Schema::Text) => true,
            _ => false,
        }
    }

    fn ask(&mut self, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        let index = self.calls.len();
        self.calls.push((request.agent.into(), request.input.into(), request.max_reply_bytes));
        let data = self.replies.get(index).ok_or_else(|| io::Error::other("private detail"))?;
        // Simulate a streamed adapter which accidentally ignores write failures.
        for chunk in data.chunks(3) {
            let _ = reply.write_all(chunk);
        }
        Ok(())
    }
}

#[test]
fn cli_runs_both_fixtures_without_a_binding_or_service() {
    for (path, expected) in [
        ("examples/tasks/triage.stane", "Decision.Bugs"),
        ("examples/tasks/estimate.stane", "Err(Problem.Unknown)"),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_stane"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["task", path])
            .output().unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), expected);
    }
    for (reply, expected) in [("Some(60)", "Ok(60)"), ("Some(61)", "Err(Problem.OutsideRange)")] {
        let source = ESTIMATE.replace("=> None", &format!("=> {reply}"));
        assert_eq!(compile(source.as_bytes()).unwrap().run_mock().unwrap(), expected);
    }
}

#[test]
fn replies_are_checked_then_canonicalised_before_the_next_call() {
    let task = compile(TRIAGE.as_bytes()).unwrap();
    assert_eq!(task.name(), "Triage");
    assert_eq!(task.call_count(), 2);
    let mut host = Recorder::new(vec![FIRST, b"new Review { agrees: false }"]);
    assert_eq!(task.run(ISSUE, &mut host).unwrap(), "Decision.Human");
    assert_eq!(host.calls, vec![
        ("Reader".into(), r#""A new issue""#.into(), 512),
        ("Checker".into(), "new Proposal { label: Label.Bug, score: 92 }".into(), 512 - FIRST.len()),
    ]);
    // Running recorded replies is a separate, explicit operation.
    assert_eq!(task.run_mock().unwrap(), "Decision.Bugs");
    assert_eq!(task.run_mock().unwrap(), "Decision.Bugs");
}

#[test]
fn malformed_input_or_missing_second_binding_stops_before_first_dispatch() {
    let task = compile(TRIAGE.as_bytes()).unwrap();
    let mut host = Recorder::new(vec![FIRST, SECOND]);
    for input in ["", "1", "new Review { agrees: true }", "join(\"a\", \"b\")", "\"ok\" true"] {
        assert!(task.run(input.as_bytes(), &mut host).is_err());
    }
    host.missing = Some("Checker");
    assert!(task.run(ISSUE, &mut host).is_err());
    assert!(host.calls.is_empty());
}

#[test]
fn invalid_or_ineligible_proposal_never_reaches_checker() {
    let task = compile(TRIAGE.as_bytes()).unwrap();
    let bad: &[&[u8]] = &[
        b"", b"\xff", b"new Review { agrees: true }",
        b"new Proposal { label: Label.Bug }",
        b"new Proposal { label: Label.Bug, score: \"98\" }",
        b"new Proposal { label: Label.Bug, score: 90, score: 91 }",
        b"new Proposal { label: Label.Bug, score: 90, tool: true }",
        b"new Proposal { label: Label.Bug, score: 90 + 2 }",
        b"new Proposal { label: Label.Bug, score: 91 } perform Send()",
        b"new Proposal { label: Label.Admin, score: 95 }",
        b"new Proposal { label: Label.Bug, score: 79 }",
        b"new Proposal { label: Label.Bug, score: 101 }",
        b"new Proposal { label: Label.Question, score: 95 }",
    ];
    for &reply in bad {
        let mut host = Recorder::new(vec![reply, SECOND]);
        let failure = task.run(ISSUE, &mut host).unwrap_err();
        assert!(failure.starts_with("ST320"), "{failure}");
        assert_eq!(host.calls.len(), 1);
    }
    let mut host = Recorder::new(vec![FIRST, b"new Review { agrees: 1 }"]);
    assert!(task.run(ISSUE, &mut host).is_err());
    assert_eq!(host.calls.len(), 2);
}

#[test]
fn a_transport_error_is_final_and_does_not_leak_adapter_details() {
    let task = compile(TRIAGE.as_bytes()).unwrap();
    for replies in [vec![], vec![FIRST]] {
        let attempts = replies.len() + 1;
        let mut host = Recorder::new(replies);
        let err = task.run(ISSUE, &mut host).unwrap_err();
        assert!(err.starts_with("ST330") && !err.contains("private detail"));
        assert_eq!(host.calls.len(), attempts);
    }
}

const ECHO: &str = r#"stane "next"
fn echo(x: Text) -> Text { return x }
agent Echo(Text) -> Text
task Repeat(value: Text) -> Text {
    allow { Echo.ask }
    budget { calls 2 input 7 output 10 }
    let first = ask Echo<Text>(value)
    let second = ask Echo<Text>(first)
    return echo(second)
}"#;

#[test]
fn budgets_charge_cumulative_utf8_bytes_and_stop_on_stream_overflow() {
    let value = "\"é\"".as_bytes(); // four wire bytes, including the quotes
    let exact = compile(ECHO.as_bytes()).unwrap();
    let mut host = Recorder::new(vec![b"  \"a\"  ", b"\"b\""]);
    assert_eq!(exact.run(value, &mut host).unwrap(), "\"b\"");
    assert_eq!(host.calls[1], ("Echo".into(), "\"a\"".into(), 3));
    for (from, to, attempts) in [
        ("input 7", "input 3", 0),
        ("input 7", "input 6", 1),
        ("output 10", "output 7", 1),
        ("output 10", "output 9", 2),
    ] {
        let task = compile(ECHO.replace(from, to).as_bytes()).unwrap();
        let mut host = Recorder::new(vec![b"  \"a\"  ", b"\"b\""]);
        assert!(task.run(value, &mut host).unwrap_err().starts_with("ST310"));
        assert_eq!(host.calls.len(), attempts);
    }
    // A valid prefix already filled the buffer. The adapter ignores the
    // rejected trailing write, but that must still invalidate the reply.
    let single = ECHO.replace("output 10", "output 3")
        .replace("let second = ask Echo<Text>(first)", "")
        .replace("echo(second)", "echo(first)");
    let small = compile(single.as_bytes()).unwrap();
    let mut host = Recorder::new(vec![b"\"a\"x"]);
    assert!(small.run(value, &mut host).unwrap_err().starts_with("ST310"));
    assert_eq!(host.calls.len(), 1);
}

#[test]
fn static_checks_reject_ambiguous_names_effects_typed_mismatches_and_stale_inputs() {
    for (old, new) in [
        ("calls 2", "calls 1"), ("calls 2", "calls 17"),
        ("input 512", "input 0"), ("output 512", "output 65537"),
        ("Reader.ask, Checker.ask", "Reader.ask"),
        ("Checker.ask", "Reader.ask"), ("Reader.ask", "Unknown.ask"),
        ("ask Reader", "ask Unknown"), ("ask Reader", "perform Reader"),
        ("agent Checker", "agent Reader"), ("Checker(Proposal)", "Checker(Review)"),
        ("Reader<Proposal>", "Reader<Review>"), ("<Review>(proposal)", "<Review>(issue)"),
        ("let review =", "let proposal ="), ("assert eligible", "assert route"),
        ("return route(review)", "return route(proposal)"),
        ("-> Decision {\n    allow", "-> Bool {\n    allow"),
        ("mock Triage", "mock Wrong"), ("Reader =>", "Checker =>"),
        ("score: 92", "score: 90 + 2"), ("agrees: true", "agrees: 1"),
        ("agent Reader", "type A { id: Text, kind: Text }\ntool Send(a: A) -> Receipt = managed(\"a/b\") key id category kind\nagent Reader"),
    ] {
        let source = TRIAGE.replace("\r\n", "\n");
        let bad = source.replace(old, new);
        assert_ne!(source, bad);
        assert!(compile(bad.as_bytes()).is_err(), "accepted {old} -> {new}");
    }
    assert!(compile(format!("{TRIAGE}\nfn extra() -> Int {{ return 1 }}").as_bytes()).is_err());
    assert!(compile(&vec![b' '; stane::MAX_SOURCE_BYTES + 1]).is_err());
}

#[test]
fn mocks_are_optional_for_hosts_and_mandatory_for_offline_playback() {
    let (source, _) = TRIAGE.split_once("mock Triage").unwrap();
    let task = compile(source.as_bytes()).unwrap();
    assert!(task.run_mock().is_err());
    let mut host = Recorder::new(vec![FIRST, SECOND]);
    assert_eq!(task.run(ISSUE, &mut host).unwrap(), "Decision.Bugs");
}

#[test]
fn only_a_set_input_can_be_shared_and_a_change_closes_every_view() {
    let task = compile(TRIAGE.as_bytes()).unwrap();
    let mut owner = task.input_owner();
    let mut host = Recorder::new(vec![FIRST, SECOND]);
    assert!(owner.borrow().is_none());
    assert!(owner.run(&mut host).unwrap_err().starts_with("ST331"));
    assert!(host.calls.is_empty());
    owner.set(ISSUE).unwrap();
    {
        let ledger = owner.borrow().unwrap();
        let review = owner.borrow().unwrap();
        assert_eq!(ledger.read().unwrap(), review.read().unwrap());
        assert_eq!(ledger.read().unwrap().as_bytes(), ISSUE);
        owner.begin_change();
        assert!(owner.borrow().is_none());
        assert!(owner.run(&mut host).unwrap_err().starts_with("ST331"));
        assert!(ledger.read().unwrap_err().starts_with("ST331"));
        assert!(review.read().unwrap_err().starts_with("ST331"));
    }
    assert!(owner.borrow().is_none());
    let next = br#""Updated issue""#;
    owner.set(next).unwrap();
    assert_eq!(owner.borrow().unwrap().read().unwrap().as_bytes(), next);
    assert_eq!(owner.run(&mut host).unwrap(), "Decision.Bugs");
    assert_eq!(host.calls[0].1.as_bytes(), next);
    owner.set(ISSUE).unwrap();
    assert!(owner.run(&mut host).unwrap_err().starts_with("ST332"));
    assert_eq!(host.calls.len(), 2);
}

#[test]
fn a_bad_replacement_cannot_reopen_the_previous_version_or_disrupt_another_owner() {
    let task = compile(TRIAGE.as_bytes()).unwrap();
    let mut parent = task.input_owner();
    let mut other = task.input_owner();
    parent.set(ISSUE).unwrap();
    other.set(br#""Separate issue""#).unwrap();
    let reader = other.borrow().unwrap();
    let msg = parent.set(br#""private-sentinel" true"#).unwrap_err();
    assert_eq!(msg, "ST300 invalid task input");
    assert!(parent.borrow().is_none());
    assert_eq!(reader.read().unwrap(), r#""Separate issue""#);
    assert!(parent.set(b"42").is_err());
    assert!(parent.borrow().is_none());
}

struct Invalidate<'a> {
    owner: &'a stane::tasks::TaskInput<'a>,
    during: usize,
    calls: usize,
}

impl Adapter for Invalidate<'_> {
    fn supports(&self, _: &str, _: &Schema, _: &Schema) -> bool {
        if self.during == 0 {
            self.owner.begin_change();
        }
        true
    }

    fn ask(&mut self, _: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        self.calls += 1;
        if self.during == self.calls {
            self.owner.begin_change();
        }
        reply.write_all(if self.calls == 1 { FIRST } else { SECOND })
    }
}

#[test]
fn withdrawal_blocks_dispatch_forwarding_and_the_final_result() {
    let task = compile(TRIAGE.as_bytes()).unwrap();
    for during in 0..=2 {
        let mut parent = task.input_owner();
        parent.set(ISSUE).unwrap();
        let mut host = Invalidate { owner: &parent, during, calls: 0 };
        let err = parent.run(&mut host).unwrap_err();
        assert!(err.starts_with("ST331"));
        assert_eq!(host.calls, during);
        assert!(parent.borrow().is_none());
        parent.set(ISSUE).unwrap();
        let mut again = Recorder::new(vec![FIRST, SECOND]);
        assert!(parent.run(&mut again).unwrap_err().starts_with("ST332"));
        assert!(again.calls.is_empty());
    }
}

#[test]
fn concurrent_readers_lose_access_together_before_replacement() {
    let task = compile(TRIAGE.as_bytes()).unwrap();
    let mut parent = task.input_owner();
    parent.set(ISSUE).unwrap();
    let gates = std::sync::Barrier::new(3);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            let child = parent.borrow().unwrap();
            let gate = &gates;
            scope.spawn(move || {
                let first = child.read();
                gate.wait();
                gate.wait();
                assert_eq!(first.unwrap().as_bytes(), ISSUE);
                assert!(child.read().is_err());
            });
        }
        gates.wait();
        parent.begin_change();
        gates.wait();
        assert!(parent.borrow().is_none());
    });
    parent.set(br#""New version""#).unwrap();
    assert_eq!(parent.borrow().unwrap().read().unwrap(), r#""New version""#);
}

#[test]
fn one_owner_cannot_dispatch_two_chains_concurrently() {
    let task = compile(TRIAGE.as_bytes()).unwrap();
    let mut parent = task.input_owner();
    parent.set(ISSUE).unwrap();
    let gate = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let attempt = || {
            let mut host = Recorder::new(vec![FIRST, SECOND]);
            gate.wait();
            (parent.run(&mut host), host.calls.len())
        };
        let first = scope.spawn(attempt);
        let second = attempt();
        let results = [first.join().unwrap(), second];
        assert_eq!(results.iter().filter(|(r, n)| r.as_deref() == Ok("Decision.Bugs") && *n == 2).count(), 1);
        assert_eq!(results.iter().filter(|(r, n)| r.as_ref().is_err_and(|e| e.starts_with("ST332")) && *n == 0).count(), 1);
    });
}

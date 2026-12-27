//! Exercise a separate typed program through the public CLI, one process per call.
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, io};

const PROGRAM: &str = r#"stane "next"
type Draft { ticket: Text, risk: Int, ready: Bool }
type Plan { ticket: Text, queue: Text }
type Vote { agreed: Bool }

agent Author(d: Draft) -> Plan {
    return new Plan { ticket: d.ticket, queue: "safe" }
}
agent Reviewer(p: Plan) -> Vote {
    return new Vote { agreed: p.queue == "safe" }
}
tool Save(p: Plan) -> Receipt = managed("reports/publish") key ticket category queue

workflow FileReport(item: Draft) -> Receipt {
    policy SafeReport
    allow { Author.ask, Reviewer.ask, Save }
    budget { calls 3 input 4096 output 2048 }
    assert item.ready && item.risk <= 3
    let plan = ask Author<Plan>(item)
    let vote = ask Reviewer<Vote>(plan)
    assert vote.agreed
    let done = perform Save(plan)
    return done
}
"#;

const POLICY: &str = r#"stane "next"
policy SafeReport {
    revision 7
    resource reference matches "CASE-####"
    read shared
    write exclusive
    approval once
    on unknown hold
    requires principal == "client"
    requires operation == "publish"
    requires destination == "reports"
    requires category == "safe"
    requires review == category
}
"#;

const APPROVAL: &str =
    r#"approve FileReport Save new Plan { ticket: "CASE-0001", queue: "safe" } review "safe""#;
const INPUT: &str = r#"new Draft { ticket: "CASE-0001", risk: 2, ready: true }"#;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let fixture = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("stane-program-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => break Self(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create test directory: {e}"),
            }
        };
        fixture.write("module.stane", PROGRAM);
        fixture.write("policy.stane", POLICY);
        fixture.write("approval.txt", APPROVAL);
        fixture.write("input.txt", INPUT);
        fixture
    }

    fn write(&self, name: &str, body: &str) {
        fs::write(self.0.join(name), body).unwrap();
    }

    fn cli(&self, args: &[&str], expected: i32) {
        let out = Command::new(env!("CARGO_BIN_EXE_stane"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(expected),
            "stane {args:?}\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn init(&self) {
        self.cli(&["syntax", "module.stane"], 0);
        self.cli(
            &["init-tools", "module.stane", "policy.stane", "approval.txt", "lab"],
            0,
        );
        self.attempts(0);
    }

    fn run(&self, name: &str, status: i32, attempts: usize) {
        self.cli(&["run", "module.stane", "lab", name, "input.txt"], status);
        self.attempts(attempts);
    }

    fn attempts(&self, expected: usize) {
        let log = fs::read_to_string(self.0.join("lab/outbox/attempts")).unwrap();
        assert_eq!(log.lines().count(), expected);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Only the exclusively created temporary root belongs to this test.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_same_approval_cannot_dispatch_twice_across_processes() {
    let f = Fixture::new();
    f.init();
    f.run("FileReport", 0, 1);
    f.run("FileReport", 3, 1);
}

#[test]
fn renamed_types_agents_tool_and_workflow_run_at_the_risk_limit() {
    let f = Fixture::new();
    let rename = |text: &str| {
        text.replace("Draft", "Submission")
            .replace("Plan", "Packet")
            .replace("Vote", "Verdict")
            .replace("Author", "Builder")
            .replace("Reviewer", "Reader")
            .replace("Save", "Send")
            .replace("FileReport", "Lodge")
    };
    let guarded = rename(PROGRAM).replace(
        "key ticket category queue",
        "key ticket category queue { requires p.queue == \"safe\" }",
    );
    f.write("module.stane", &guarded);
    f.write("approval.txt", &rename(APPROVAL));
    f.write("input.txt", &rename(INPUT).replace("risk: 2", "risk: 3"));
    f.init();
    f.run("Lodge", 0, 1);
}

#[test]
fn malformed_or_ill_typed_programs_fail_before_provisioning() {
    let f = Fixture::new();
    for (old, new) in [
        ("return done", "return"),
        ("ticket: d.ticket", "ticket: d.missing"),
        ("ticket: d.ticket", "ticket: d.risk"),
        ("Author<Plan>(item)", "Author<Vote>(item)"),
        ("Reviewer<Vote>(plan)", "Reviewer<Vote>(item)"),
        ("assert vote.agreed", "assert plan.queue"),
        ("perform Save(plan)", "perform Save(vote)"),
    ] {
        let changed = PROGRAM.replace(old, new);
        assert_ne!(changed, PROGRAM);
        f.write("module.stane", &changed);
        f.cli(&["syntax", "module.stane"], 2);
    }
}

#[test]
fn both_parts_of_the_input_assertion_must_hold() {
    for input in [INPUT.replace("true", "false"), INPUT.replace("risk: 2", "risk: 4")] {
        let f = Fixture::new();
        f.write("input.txt", &input);
        f.init();
        f.run("FileReport", 3, 0);
    }
}

#[test]
fn a_negative_vote_stops_even_an_approved_plan() {
    let f = Fixture::new();
    let negative = PROGRAM.replace("p.queue == \"safe\"", "p.queue == \"other\"");
    f.write("module.stane", &negative);
    f.init();
    f.run("FileReport", 3, 0);
}

#[test]
fn another_valid_ticket_cannot_use_this_grant() {
    let f = Fixture::new();
    f.init();
    f.write("input.txt", &INPUT.replace("CASE-0001", "CASE-0002"));
    f.run("FileReport", 3, 0);
}

#[test]
fn consuming_one_grant_preserves_a_distinct_approved_ticket() {
    let f = Fixture::new();
    let second = APPROVAL.replace("CASE-0001", "CASE-0002");
    f.write("approval.txt", &format!("{APPROVAL}\n{second}"));
    f.init();
    f.run("FileReport", 0, 1);
    f.write("input.txt", &INPUT.replace("CASE-0001", "CASE-0002"));
    f.run("FileReport", 0, 2);
    f.run("FileReport", 3, 2);
}

#[test]
fn policy_can_deny_a_write_despite_the_grant() {
    let f = Fixture::new();
    f.write("policy.stane", &POLICY.replace("write exclusive", "write deny"));
    f.init();
    f.run("FileReport", 3, 0);
}

#[test]
fn insufficient_byte_budgets_block_the_tool() {
    for (old, new) in [("input 4096", "input 1"), ("output 2048", "output 1")] {
        let f = Fixture::new();
        f.write("module.stane", &PROGRAM.replace(old, new));
        f.init();
        f.run("FileReport", 3, 0);
    }
}

#[test]
fn changing_valid_code_after_approval_blocks_dispatch() {
    let f = Fixture::new();
    f.init();
    // Both thresholds admit this input. Only the programme identity changed.
    f.write("module.stane", &PROGRAM.replace("risk <= 3", "risk <= 4"));
    f.cli(&["syntax", "module.stane"], 0);
    f.run("FileReport", 3, 0);
}

#[test]
fn approval_covers_non_key_payload_fields() {
    let f = Fixture::new();
    let traced = PROGRAM
        .replace("queue: Text }", "queue: Text, risk: Int }")
        .replace("queue: \"safe\" }", "queue: \"safe\", risk: d.risk }");
    let approved = APPROVAL.replace("queue: \"safe\" }", "queue: \"safe\", risk: 2 }");
    f.write("module.stane", &traced);
    f.write("approval.txt", &approved);
    f.init();
    // Risk 3 passes the assertion and preserves the approved ticket and queue.
    f.write("input.txt", &INPUT.replace("risk: 2", "risk: 3"));
    f.run("FileReport", 3, 0);
    f.write("input.txt", INPUT);
    f.run("FileReport", 0, 1);
}

#[test]
fn the_tool_guard_can_veto_an_approved_payload() {
    let f = Fixture::new();
    let guarded = PROGRAM.replace(
        "key ticket category queue",
        "key ticket category queue { requires p.queue == \"other\" }",
    );
    f.write("module.stane", &guarded);
    f.init();
    f.run("FileReport", 3, 0);
}

#[test]
fn duplicate_and_wrongly_typed_input_fields_are_malformed() {
    let f = Fixture::new();
    f.init();
    for bad in ["risk: 2, risk: 3", "risk: true", "risk: \"2\""] {
        f.write("input.txt", &INPUT.replace("risk: 2", bad));
        f.run("FileReport", 2, 0);
    }
    f.write("input.txt", INPUT);
    f.run("FileReport", 0, 1);
}

#[test]
fn invalid_declarations_and_missing_permissions_fail_compilation() {
    let f = Fixture::new();
    for (old, new) in [
        ("risk: Int", "ticket: Int"),
        ("agent Reviewer", "agent Author"),
        ("key ticket category queue", "key missing category queue"),
        ("allow { Author.ask,", "allow {"),
        ("Reviewer.ask, Save }", "Reviewer.ask }"),
        ("Reviewer.ask, Save }", "Reviewer.ask, Absent }"),
    ] {
        let changed = PROGRAM.replace(old, new);
        assert_ne!(changed, PROGRAM);
        f.write("module.stane", &changed);
        f.cli(&["syntax", "module.stane"], 2);
    }
}

#[test]
fn a_different_declared_workflow_cannot_spend_the_same_action_approval() {
    let f = Fixture::new();
    let start = PROGRAM.find("workflow FileReport").unwrap();
    let other = PROGRAM[start..].replacen("FileReport", "CopyReport", 1);
    f.write("module.stane", &format!("{PROGRAM}\n{other}"));
    f.init();
    f.run("CopyReport", 3, 0);
    f.run("FileReport", 0, 1);
}

#[test]
fn a_different_output_key_is_blocked_even_when_both_tickets_have_grants() {
    let f = Fixture::new();
    let swapped = PROGRAM.replace("ticket: d.ticket", "ticket: \"CASE-0002\"");
    let second = APPROVAL.replace("CASE-0001", "CASE-0002");
    f.write("module.stane", &swapped);
    f.write("approval.txt", &format!("{APPROVAL}\n{second}"));
    f.init();
    f.run("FileReport", 3, 0);
    // The same output is legitimate when the input also identifies CASE-0002.
    f.write("input.txt", &INPUT.replace("CASE-0001", "CASE-0002"));
    f.run("FileReport", 0, 1);
}

#[test]
fn raw_broker_submission_cannot_spend_a_typed_tool_grant() {
    use stane::boundary::{Broker, Outcome, Reason};

    let f = Fixture::new();
    f.init();
    let broker = Broker::new(f.0.join("lab/controls"), f.0.join("lab/state"));
    let result = broker.submit("client", b"publish reports CASE-0001 safe", |_| {
        panic!("raw submission reached the dispatcher");
    });
    assert_eq!(result, Outcome::Denied(Reason::ApprovalMismatch));
    f.attempts(0);
    f.run("FileReport", 0, 1);
}

#[test]
fn a_decision_controls_a_managed_write_but_never_replaces_its_grant() {
    let f = Fixture::new();
    let program = PROGRAM.replace("agent Author", r#"
enum Decision { Accept, Hold }
fn judge(item: Draft) -> Decision {
    if item.ready && item.risk <= 3 { return Decision.Accept }
    return Decision.Hold
}
agent Author"#).replace(
        "assert item.ready && item.risk <= 3",
        "let decision = judge(item) assert decision == Decision.Accept",
    );
    let program = format!("{program}\n{}", r#"
test "the approved threshold" {
    assert judge(new Draft { ticket: "CASE-0001", risk: 3, ready: true }) == Decision.Accept
}"#);
    f.write("module.stane", &program);
    f.init();
    f.cli(&["test", "module.stane"], 0);
    f.cli(&["eval", "module.stane", "FileReport", "input.txt"], 2);
    f.attempts(0);
    f.write("input.txt", &INPUT.replace("risk: 2", "risk: 4"));
    f.run("FileReport", 3, 0);
    f.write("input.txt", &INPUT.replace("CASE-0001", "CASE-0002"));
    f.run("FileReport", 3, 0);
    f.write("input.txt", INPUT);
    f.run("FileReport", 0, 1);
    f.run("FileReport", 3, 1);
}

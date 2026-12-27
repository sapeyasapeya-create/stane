//! Portable tests using the same source, input and operator files as the guide.
use stane::boundary::{Broker, Outcome, Reason};
use stane::program::{self, Decision};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const BUILD: &str = include_str!("fixtures/programs/build/module.stane");

struct Example {
    src: PathBuf,
    lab: PathBuf,
}

impl Example {
    fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/programs").join(name);
        let lab = std::env::temp_dir().join(format!(
            "stane-typed-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        program::init_tools(&src.join("module.stane"), &src.join("policy.stane"),
            &src.join("approved.txt"), &lab).unwrap();
        Self { src, lab }
    }

    fn run(&self, entry: &str, case: &str) -> program::Report {
        program::run(&self.src.join("module.stane"), &self.lab, entry,
            &self.src.join(format!("{case}.txt"))).unwrap()
    }

    fn out(&self, name: &str) -> String {
        fs::read_to_string(self.lab.join("outbox").join(name)).unwrap()
    }
}

impl Drop for Example {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.lab);
    }
}

#[test]
fn release_stops_bad_tests_then_rejects_a_different_commit() {
    let f = Example::new("build");
    let denied = f.run("Stage", "failed");
    assert_eq!(denied.turns.len(), 2);
    assert!(matches!(denied.decision, Decision::AssertionFailed { .. }));
    let changed = f.run("Stage", "changed");
    assert!(changed.turns[1].contains("approved: true"));
    assert_eq!(changed.decision, Decision::Tool(Outcome::Denied(Reason::ApprovalMismatch)));
    assert_eq!(f.out("attempts"), "");
    assert!(f.run("Stage", "ready").created());
    assert_eq!(f.out("attempts"), "BUILD-0018\n");
    assert_eq!(f.out("BUILD-0018"), concat!(
        "Stage Queue builds/queue\n",
        "new Job { commit: \"9f8dc2a\", target: \"staging\", ticket: \"BUILD-0018\" }\n"
    ));
}

#[test]
fn one_penny_changes_the_approval_and_a_larger_amount_hits_the_tool_limit() {
    let f = Example::new("invoices");
    assert_eq!(f.run("ReviewInvoice", "over-limit").decision, Decision::ToolRequirementFailed);
    assert_eq!(f.run("ReviewInvoice", "changed").decision,
        Decision::Tool(Outcome::Denied(Reason::ApprovalMismatch)));
    assert_eq!(f.out("attempts"), "");
    assert!(f.run("ReviewInvoice", "unmatched").created());
    assert!(f.run("Investigate", "duplicate").created());
    assert_eq!(f.out("attempts"), "INV-00042\nINV-00043\n");
    assert!(f.out("INV-00042").contains("pence: 18450"));
    assert_eq!(f.out("INV-00043"), concat!(
        "Investigate FlagDuplicate accounts/flag\n",
        "new Alert { desk: \"audit\", number: \"INV-00043\", reason: \"duplicate\" }\n"
    ));
}

#[test]
fn same_shape_does_not_make_two_record_types_interchangeable() {
    let text = BUILD.replace("agent Engineer", concat!(
        "type Copy { ticket: Text, commit: Text, target: Text }\nagent Engineer"
    )).replace("let job = new Job", "let job = new Copy");
    assert_eq!(program::compile(text.as_bytes()).unwrap_err().code, "ST120");
}

#[test]
fn a_mismatched_independent_record_blocks_the_call() {
    let f = Example::new("build");
    fs::write(f.lab.join("controls/BUILD-0018.review"), "production").unwrap();
    assert_eq!(f.run("Stage", "ready").decision, Decision::Tool(Outcome::Denied(Reason::EvidenceMismatch)));
    assert_eq!(f.out("attempts"), "");
}

#[test]
fn concurrent_runs_share_the_brokers_lock_and_spent_state() {
    let f = Example::new("build");
    let broker = Broker::new(f.lab.join("controls"), f.lab.join("state"));
    let reader = broker.borrow_for_read("BUILD-0018").unwrap();
    assert_eq!(f.run("Stage", "ready").decision, Decision::Tool(Outcome::Denied(Reason::Busy)));
    drop(reader);
    let ready = std::sync::Barrier::new(2);
    let results = std::thread::scope(|s| {
        let go = || {
            ready.wait();
            f.run("Stage", "ready").decision
        };
        let first = s.spawn(go);
        let second = go();
        [first.join().unwrap(), second]
    });
    assert!(results.contains(&Decision::Tool(Outcome::Created)));
    assert!(results.iter().any(|r| matches!(r, Decision::Tool(
        Outcome::Denied(Reason::Busy | Reason::AlreadyUsed)
    ))));
    assert_eq!(f.out("attempts"), "BUILD-0018\n");
}

#[test]
fn literal_files_never_evaluate_code_and_preserve_integer_bounds() {
    let f = Example::new("build");
    let path = f.lab.join("sample.txt");
    let src = fs::read_to_string(f.src.join("ready.txt")).unwrap();
    for value in ["9223372036854775807", "-9223372036854775808"] {
        fs::write(&path, src.replace("openIssues: 0", &format!("openIssues: {value}"))).unwrap();
        let r = program::run(&f.src.join("module.stane"), &f.lab, "Stage", &path).unwrap();
        assert!(matches!(r.decision, Decision::AssertionFailed { .. }));
    }
    for value in ["9223372036854775808", "-9223372036854775809", "b.openIssues", "true || false"] {
        fs::write(&path, src.replace("openIssues: 0", &format!("openIssues: {value}"))).unwrap();
        assert!(program::run(&f.src.join("module.stane"), &f.lab, "Stage", &path).is_err());
    }
    assert_eq!(f.out("attempts"), "");
}

#[test]
fn reject_unbounded_expressions_invalid_routes_and_incomplete_plans() {
    let too_deep = format!("{}true", "!".repeat(2000));
    for (old, new) in [
        ("builds/queue", "../queue"),
        ("builds/queue", "https://example.com"),
        ("key ticket category target", "key ticket category ticket"),
        ("b.passed", too_deep.as_str()),
        ("calls 3", "calls 2"),
        ("b.openIssues == 0", "b.openIssues < 1 < 2"),
        ("return receipt", "return job"),
        ("verdict.approved", "verdict.approved == 1"),
        ("target: \"staging\"", "target: \"staging\", extra: 2"),
    ] {
        let bad = BUILD.replace(old, new);
        assert_ne!(bad, BUILD);
        assert!(program::compile(bad.as_bytes()).is_err(), "{new}");
    }
}

#[test]
fn an_unconfirmed_write_keeps_the_approval_spent() {
    let f = Example::new("build");
    fs::write(f.lab.join("outbox/BUILD-0018"), "existing").unwrap();
    assert_eq!(f.run("Stage", "ready").decision, Decision::Tool(Outcome::Unknown));
    assert_eq!(f.run("Stage", "ready").decision, Decision::Tool(Outcome::Denied(Reason::AlreadyUsed)));
    assert_eq!(f.out("BUILD-0018"), "existing");
    assert_eq!(f.out("attempts"), "BUILD-0018\n");
}

#[test]
fn guide_adds_a_new_field_and_region_rule_without_rebuilding() {
    let f = Example::new("build");
    let module = f.lab.join("regional.stane");
    let grants = f.lab.join("regional.txt");
    let input = f.lab.join("input.txt");
    let lab = f.lab.join("regional");
    let edited = BUILD
        .replace("type Build {", "type Build { region: Text,")
        .replace("type Job {", "type Job { region: Text,")
        .replace("let job = new Job {", "let job = new Job { region: build.region,")
        .replace("requires job.commit", "requires job.region == \"uk\"\n    requires job.commit");
    fs::write(&module, edited).unwrap();
    let approval = fs::read_to_string(f.src.join("approved.txt")).unwrap()
        .replace("target: \"staging\"", "target: \"staging\", region: \"uk\"");
    fs::write(&grants, approval).unwrap();
    program::init_tools(&module, &f.src.join("policy.stane"), &grants, &lab).unwrap();

    let original = fs::read_to_string(f.src.join("ready.txt")).unwrap();
    let run = |region: &str| {
        fs::write(&input, original.replace("new Build {",
            &format!("new Build {{ region: \"{region}\","))).unwrap();
        program::run(&module, &lab, "Stage", &input).unwrap().decision
    };
    assert_eq!(run("elsewhere"), Decision::ToolRequirementFailed);
    assert_eq!(run("uk"), Decision::Tool(Outcome::Created));
    assert_eq!(fs::read_to_string(lab.join("outbox/attempts")).unwrap(), "BUILD-0018\n");
    assert!(fs::read_to_string(lab.join("outbox/BUILD-0018")).unwrap().contains("region: \"uk\""));
}

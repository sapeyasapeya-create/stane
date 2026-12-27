//! The same entry, task and reviewed guard used in the beginner guides.
use stane::application::{self, Outcome};
use stane::program::{Data, Schema};
use stane::tasks::{Adapter, Request};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/applications").join(name)
}

struct Project(PathBuf);
impl Project {
    fn new(name: &str) -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("stane-app-{}-{}", std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&dir).unwrap();
        for file in fs::read_dir(example(name)).unwrap() {
            let file = file.unwrap();
            fs::copy(file.path(), dir.join(file.file_name())).unwrap();
        }
        Self(dir)
    }

    fn edit(&self, name: &str, old: &str, new: &str) {
        let path = self.0.join(name);
        let original = fs::read_to_string(&path).unwrap();
        assert!(original.contains(old));
        fs::write(path, original.replace(old, new)).unwrap();
    }

    fn load(&self) -> Result<application::Application, String> {
        application::load(&self.0.join("main.stane"))
    }
}
impl Drop for Project {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

fn facts(recorded: i64) -> Data {
    Data::Record([
        ("recordedPence".into(), Data::Int(recorded)),
        ("duplicate".into(), Data::Bool(false)),
    ].into())
}

struct Agents {
    calls: Vec<String>,
    first: &'static str,
    second: &'static str,
}

impl Adapter for Agents {
    fn supports(&self, name: &str, _: &Schema, _: &Schema) -> bool {
        matches!(name, "Reader" | "Checker")
    }

    fn ask(&mut self, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        self.calls.push(request.agent.to_owned());
        reply.write_all(if request.agent == "Reader" { self.first } else { self.second }.as_bytes())
    }
}

const VALID: &str = "new Extract { pence: 18450, legible: true }";

#[test]
fn imports_names_types_and_exact_authority_survive_the_full_route() {
    let app = application::load(&example("invoices/main.stane")).unwrap();
    assert_eq!(app.name(), "ProcessInvoice");
    let mut agents = Agents { calls: vec![], first: VALID, second: "Ok(18450)" };
    let proposal = app.propose(br#""INV-42""#, &mut agents, || true).unwrap();
    assert_eq!(agents.calls, ["Reader", "Checker"]);
    let Outcome::Apply(permit) = proposal.evaluate(facts(18450), true).unwrap() else { panic!() };
    let mut writes = 0;
    permit.perform(|guard, args| {
        assert_eq!(guard.operation, "QueueReview");
        assert_eq!(guard.destination, "reviewQueue");
        assert_eq!(args, Data::Record([("proposedPence".to_owned(), Data::Int(18450))].into()));
        writes += 1;
    });
    assert_eq!(writes, 1);
    assert!(matches!(app.propose_mock().unwrap().evaluate(facts(18449), true).unwrap(),
        Outcome::Reject(reason) if reason == "InvalidAmount"));
    assert!(matches!(app.propose_mock().unwrap().evaluate(facts(18450), false).unwrap(),
        Outcome::Hold(reason) if reason == "NeedsApproval"));
    assert!(app.propose_mock().unwrap().evaluate(Data::Bool(true), true).is_err());
}

#[test]
fn an_err_stops_before_evidence_and_a_malformed_reply_never_advances() {
    let app = application::load(&example("invoices/main.stane")).unwrap();
    for (first, second, count, expected) in [
        ("new Extract { pence: 0, legible: false }", "", 1, "Unreadable"),
        (VALID, "Err(Stop.Disputed)", 2, "Disputed"),
    ] {
        let mut agents = Agents { calls: vec![], first, second };
        let p = app.propose(br#""invoice""#, &mut agents, || true).unwrap();
        assert_eq!(agents.calls.len(), count);
        assert!(p.args().is_none());
        assert!(matches!(p.evaluate(Data::Bool(true), true).unwrap(),
            Outcome::Stopped(why) if why == expected));
    }
    let mut agents = Agents { calls: vec![], first: "perform QueueReview(permit)", second: "" };
    let err = app.propose(br#""invoice""#, &mut agents, || true).err().unwrap();
    assert!(err.contains("ST320") && !err.contains("QueueReview"));
    assert_eq!(agents.calls, ["Reader"]);
    agents.calls.clear();
    assert!(app.propose(br#""invoice""#, &mut agents, || false).is_err());
    assert!(agents.calls.is_empty());
}

#[test]
fn task_locks_fail_closed_and_invalid_tail_cannot_refresh_them() {
    let scratch = Project::new("invoices");
    let entry = scratch.0.join("read.stane");
    let old = fs::read(scratch.0.join("read.stane.lock")).unwrap();
    scratch.edit("amounts.stane", "above 0", "above 100");
    assert!(scratch.load().unwrap_err().contains("ST141"));
    scratch.edit("read.stane", "return accept(pence)", "return accept(unknown)");
    assert!(stane::tasks::lock(&entry).is_err());
    assert_eq!(fs::read(scratch.0.join("read.stane.lock")).unwrap(), old);
    scratch.edit("read.stane", "accept(unknown)", "accept(pence)");
    stane::tasks::lock(&entry).unwrap();
    assert!(scratch.load().is_ok());
}

#[test]
fn review_is_a_link_time_contract_and_cannot_be_bypassed_by_a_fixture() {
    for (file, from, to, code) in [
        ("main.stane", "QueueReview", "OtherOperation", "ST406"),
        ("main.stane", "ReviewInvoice", "WrongGuard", "ST406"),
        ("main.stane", "ReadInvoice", "WrongTask", "ST406"),
        ("read.stane", "proposedPence", "unrelated", "ST120"),
        ("main.stane", "expect Reject(Duplicate)", "expect Reject(Invented)", "ST120"),
        ("main.stane", "return perform QueueReview(proposal) using permit",
            "let a = perform QueueReview(proposal) using permit return perform QueueReview(proposal) using permit", "ST401"),
        ("main.stane", "QueueReview(proposal)", "QueueReview(other)", "ST402"),
        ("main.stane", "using permit", "using fake", "ST403"),
        ("main.stane", "Hold(reason) => { return Hold(reason) }", "", "ST404"),
    ] {
        let scratch = Project::new("invoices");
        scratch.edit(file, from, to);
        let error = scratch.load().unwrap_err();
        assert!(error.contains(code), "{file} {from}: {error}");
    }
}

#[test]
fn cancellation_is_observed_and_the_cli_exits_nonzero_for_wrong_outcomes() {
    let project = Project::new("repairs");
    project.edit("review.stane", "Checker => new Args { requested: true }",
                 "Checker => new Args { requested: false }");
    let entry = project.0.join("main.stane");
    let observations = project.load().unwrap().scenarios();
    assert_eq!(observations[0].actual.as_deref().unwrap(), "Cancelled");
    let run = || Command::new(env!("CARGO_BIN_EXE_stane")).arg("scenario").arg(&entry).output().unwrap();
    let failed = run();
    assert_eq!(failed.status.code(), Some(1));
    let report = String::from_utf8(failed.stdout).unwrap();
    assert!(report.contains("observed Cancelled"));
    assert!(!report.contains("cupboard") && !report.contains("requested:"));
    project.edit("main.stane", "expect Apply(QueueInspection)", "expect Cancelled");
    assert!(run().status.success());
    project.edit("main.stane", "proposal.requested", "proposal.missing");
    assert!(project.load().unwrap_err().contains("ST120"));
}

#[test]
fn mock_stopped_result_is_typed_and_never_falls_through_to_the_guard() {
    let directory = Project::new("invoices");
    directory.edit("read.stane", "Checker => Ok(18450)", "Checker => Err(Stop.Disputed)");
    directory.edit("main.stane", "expect Apply(QueueReview)", "expect Stopped(Disputed)");
    let suite = directory.load().unwrap().scenarios();
    assert_eq!(suite[0].expected, "Stopped(Disputed)");
    assert!(suite.iter().all(|row| row.actual.as_deref().unwrap() == "Stopped(Disputed)"));
}

#[test]
fn a_green_child_cannot_override_the_pipeline_or_change_the_reviewed_percent() {
    let project = Project::new("releases");
    let stopped = project.load().unwrap().scenarios();
    assert_eq!(stopped[0].actual.as_deref().unwrap(), "Stopped(MissingTests)");
    project.edit("review.stane", "Reviewer => Checks.Failed",
        r#"Reviewer => Checks.Green(new Change { build: "b42", percent: 5 })"#);
    let app = project.load().unwrap();
    let pipeline = |agreed, tests| Data::Record([
        ("agreed".into(), Data::Int(agreed)),
        ("reviewed".into(), Data::Text("b42".into())),
        ("testsPassed".into(), Data::Bool(tests)),
    ].into());
    let run = |agreed, tests| app.propose_mock().unwrap().evaluate(pipeline(agreed, tests), true).unwrap();
    assert!(matches!(run(5, false), Outcome::Reject(ref why) if why == "FailedTests"));
    assert!(matches!(run(3, true), Outcome::Reject(ref why) if why == "OutsideLimit"));
    assert!(matches!(run(5, true), Outcome::Apply(_)));
}

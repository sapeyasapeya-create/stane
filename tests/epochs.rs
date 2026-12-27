//! A real second process updates synthetic authority while a child is running.
use stane::program::{Data, Schema};
use stane::tasks::{authority::Review, compile, Adapter, Request};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const REGISTER: &str = "revision 3\nINV-42 7 18450 PO-42 BILL-42\nINV-43 1 900 PO-43\n";
const TASK: &[u8] = br#"stane "next"
type Quote { target: Text, version: Int, proposedPence: Int }
enum Decision { Hold, Review(Quote) }
fn echo(q: Quote) -> Quote { return q }
fn route(q: Quote) -> Decision {
    if q.proposedPence is 0 { return Decision.Hold }
    return Decision.Review(q)
}
agent Auditor(Quote) -> Quote
child Verify(value: Quote) -> Quote {
    allow { Auditor.ask }
    budget { calls 1 input 128 output 128 }
    let copy = ask Auditor<Quote>(value)
    return echo(copy)
}
task ReviewQuote(request: Quote) -> Decision {
    allow { Verify.delegate }
    budget { calls 1 input 128 output 128 }
    let result = delegate Verify<Quote>(request)
    return route(result)
}"#;

struct Lab(PathBuf);

impl Lab {
    fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "stane-epochs-{}-{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let lab = Self(dir);
        fs::create_dir(lab.0.join("attempts")).unwrap();
        fs::write(lab.0.join("register"), REGISTER).unwrap();
        let expiry = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 300;
        fs::write(lab.0.join("approval"),
            format!("approve 5 3 ReviewQuote QueueReview INV-42 7 18450 {expiry}\n")).unwrap();
        lab
    }

    fn open(&self) -> Review {
        Review::open(&self.0, "PO-42", 7, 18450).unwrap()
    }

    fn external(&self, operation: &str) {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "another_process_can_withdraw_or_consume_the_version"])
            .env("STANE_EPOCH_TEST", operation)
            .env("STANE_EPOCH_DIR", &self.0)
            .status().unwrap();
        assert!(status.success());
    }
}

impl Drop for Lab {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[derive(Default)]
struct Echo<'a> {
    intervention: Option<&'a dyn Fn()>,
    change: Option<(&'a str, &'a str)>,
    calls: usize,
}

impl Adapter for Echo<'_> {
    fn supports(&self, name: &str, input: &Schema, output: &Schema) -> bool {
        name == "Auditor" && input == output && matches!(input, Schema::Record { name, .. } if name == "Quote")
    }

    fn ask(&mut self, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        self.calls += 1;
        assert_eq!(request.input, r#"new Quote { proposedPence: 18450, target: "INV-42", version: 7 }"#);
        if let Some(action) = self.intervention { action(); }
        match self.change {
            Some((from, to)) => reply.write_all(request.input.replace(from, to).as_bytes()),
            None => reply.write_all(request.input.as_bytes()),
        }
    }
}

fn publish(dir: &Path, file: &str, contents: &str) {
    let next = dir.join("pending");
    fs::write(&next, contents).unwrap();
    fs::rename(next, dir.join(file)).unwrap();
}

#[test]
fn another_process_can_withdraw_or_consume_the_version() {
    let task = compile(TASK).unwrap();
    if let Ok(action) = std::env::var("STANE_EPOCH_TEST") {
        let dir = PathBuf::from(std::env::var_os("STANE_EPOCH_DIR").unwrap());
        assert_eq!(dir.parent(), Some(std::env::temp_dir().as_path()));
        assert!(dir.file_name().unwrap().to_str().unwrap().starts_with("stane-epochs-"));
        match action.as_str() {
            "revision" => publish(&dir, "register", &REGISTER.replace("revision 3", "revision 4")),
            "revoke" => publish(&dir, "approval", "revoked 6\n"),
            "claim" => {
                let alias = Review::open(&dir, "BILL-42", 7, 18450).unwrap();
                assert!(alias.run(&task, &mut Echo::default()).unwrap().is_some());
            }
            _ => panic!("unknown test operation"),
        }
        return;
    }
    for action in ["revision", "revoke"] {
        let lab = Lab::new();
        let review = lab.open();
        let change = || lab.external(action);
        let mut host = Echo { intervention: Some(&change), ..Echo::default() };
        let error = review.run(&task, &mut host).err().unwrap();
        assert!(error.starts_with("ST331"));
        assert_eq!(host.calls, 1);
        assert!(Review::open(&lab.0, "INV-42", 7, 18450).is_err());
    }
    let lab = Lab::new();
    let earlier = lab.open();
    lab.external("claim");
    let mut host = Echo::default();
    assert!(earlier.run(&task, &mut host).err().unwrap().starts_with("ST332"));
    assert_eq!(host.calls, 0);
}

#[test]
fn stale_or_ambiguous_records_and_mismatched_consent_deny_before_dispatch() {
    let lab = Lab::new();
    for (name, version, amount) in [("PO-42", 6, 18450), ("INV-42", 7, 18451),
                                     ("INV-43", 1, 900), ("../PO-42", 7, 18450)] {
        assert!(Review::open(&lab.0, name, version, amount).is_err());
    }
    let approval = fs::read_to_string(lab.0.join("approval")).unwrap();
    for (from, to) in [("5 3", "5 4"), ("ReviewQuote", "Other"), ("QueueReview", "Pay"),
                       ("INV-42", "PO-42"), ("7 18450", "8 18450"), ("18450", "18451")] {
        publish(&lab.0, "approval", &approval.replace(from, to));
        assert!(Review::open(&lab.0, "PO-42", 7, 18450).is_err());
    }
    publish(&lab.0, "approval", "approve 5 3 ReviewQuote QueueReview INV-42 7 18450 1");
    assert!(Review::open(&lab.0, "INV-42", 7, 18450).is_err());
    publish(&lab.0, "approval", &approval);
    let pinned = lab.open();
    publish(&lab.0, "register", &REGISTER.replace("PO-43", "PO-42"));
    assert!(Review::open(&lab.0, "PO-42", 7, 18450).is_err());
    let mut host = Echo::default();
    assert!(pinned.run(&compile(TASK).unwrap(), &mut host).is_err());
    assert_eq!(host.calls, 0);
    assert_eq!(fs::read_dir(lab.0.join("attempts")).unwrap().count(), 0);
}

#[test]
fn mutated_recommendations_and_holds_cannot_supply_guard_arguments() {
    let task = compile(TASK).unwrap();
    for change in [("18450", "18451"), ("version: 7", "version: 8"), ("INV-42", "INV-43")] {
        let lab = Lab::new();
        let mut host = Echo { change: Some(change), ..Echo::default() };
        let err = lab.open().run(&task, &mut host).err().unwrap();
        assert!(err.starts_with("ST320"));
        assert!(lab.open().run(&task, &mut host).is_err());
        assert_eq!(host.calls, 1);
    }
    let lab = Lab::new();
    let mut host = Echo { change: Some(("18450", "0")), ..Echo::default() };
    assert!(lab.open().run(&task, &mut host).unwrap().is_none());
}

#[test]
fn handoff_rechecks_authority_and_derives_only_the_approved_public_args() {
    let lab = Lab::new();
    let review = lab.open();
    let accepted = review.run(&compile(TASK).unwrap(), &mut Echo::default()).unwrap().unwrap();
    let (target, version, args) = accepted.guard_input().unwrap();
    assert_eq!((target, version), ("INV-42", 7));
    assert_eq!(args, Data::Record(BTreeMap::from([("proposedPence".into(), Data::Int(18450))])));
    let attempts: Vec<_> = fs::read_dir(lab.0.join("attempts")).unwrap().collect();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].as_ref().unwrap().metadata().unwrap().len(), 0);
    lab.external("revoke");
    assert!(accepted.guard_input().is_err());
}

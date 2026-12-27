use stane::boundary::{Broker, Outcome, Reason};
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Barrier;
use std::thread;

const REQUEST: &[u8] = b"CREATE test DEMO-0042 housing";

fn source() -> String {
    fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/policies/referrals.stane")).unwrap()
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let fixture = loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("stane-enforcement-{}-{n}", std::process::id());
            let path = std::env::temp_dir().join(name);
            match fs::create_dir(&path) {
                Ok(()) => break Self(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create test directory: {e}"),
            }
        };
        let controls = fixture.0.join("controls");
        fs::create_dir(&controls).unwrap();
        fs::create_dir(fixture.0.join("state")).unwrap();
        let policy = source();
        fs::write(controls.join("policy.stane"), &policy).unwrap();
        fs::write(
            controls.join("DEMO-0042.grant"),
            format!("7 client CREATE test DEMO-0042 housing\n{policy}"),
        )
        .unwrap();
        fs::write(controls.join("DEMO-0042.review"), "housing").unwrap();
        fs::write(fixture.0.join("state/events"), b"").unwrap();
        fixture
    }

    fn broker(&self) -> Broker {
        Broker::new(self.0.join("controls"), self.0.join("state"))
    }

    fn expect_denial(&self, principal: &str, request: &[u8], reason: Reason) {
        let outcome = self.broker().submit(principal, request, |_| {
            panic!("denied request reached the dispatcher");
        });
        assert_eq!(outcome, Outcome::Denied(reason));
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // We only own a directory after an exclusive create_dir succeeded.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn concurrent_brokers_dispatch_the_exact_approval_once() {
    const CLIENTS: usize = 8;
    let fixture = Fixture::new();
    let barrier = Barrier::new(CLIENTS);
    let effects = AtomicUsize::new(0);
    thread::scope(|scope| {
        let handles: Vec<_> = (0..CLIENTS)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    fixture.broker().submit("client", REQUEST, |_| {
                        effects.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    })
                })
            })
            .collect();
        let mut created = 0;
        for handle in handles {
            match handle.join().unwrap() {
                Outcome::Created => created += 1,
                Outcome::Denied(Reason::Busy | Reason::AlreadyUsed) => {}
                other => panic!("unexpected race outcome: {other:?}"),
            }
        }
        assert_eq!(created, 1);
    });
    assert_eq!(effects.load(Ordering::SeqCst), 1);
}

#[test]
fn lost_acknowledgement_cannot_trigger_a_replay_after_restart() {
    let fixture = Fixture::new();
    let backend = fixture.0.join("backend");
    let result = fixture.broker().submit("client", REQUEST, |_| {
        let mut file = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&backend)?;
        file.write_all(b"created\n")?;
        file.sync_all()?;
        Err(io::Error::new(io::ErrorKind::TimedOut, "lost reply"))
    });
    assert_eq!(result, Outcome::Unknown);
    fixture.expect_denial("client", REQUEST, Reason::AlreadyUsed);
    assert!(matches!(
        fixture.broker().borrow_for_read("DEMO-0042"),
        Err(Reason::Pending)
    ));
    assert_eq!(fs::read(&backend).unwrap(), b"created\n");
}

#[test]
fn missing_journal_blocks_dispatch() {
    let fixture = Fixture::new();
    fs::remove_file(fixture.0.join("state/events")).unwrap();
    fixture.expect_denial("client", REQUEST, Reason::JournalUnavailable);
}

#[test]
fn approval_cannot_replace_missing_evidence() {
    let fixture = Fixture::new();
    fs::remove_file(fixture.0.join("controls/DEMO-0042.review")).unwrap();
    fixture.expect_denial("client", REQUEST, Reason::MissingEvidence);
}

#[test]
fn approval_is_bound_to_the_caller_and_policy_revision() {
    let fixture = Fixture::new();
    fixture.expect_denial("another", REQUEST, Reason::ApprovalMismatch);
    fs::write(
        fixture.0.join("controls/policy.stane"),
        source().replace("revision 7", "revision 8"),
    ).unwrap();
    fixture.expect_denial("client", REQUEST, Reason::ApprovalMismatch);
}

#[test]
fn malformed_requests_never_reach_the_backend() {
    let fixture = Fixture::new();
    let oversized = vec![b'x'; 65_537];
    for request in [
        b"CREATE".as_slice(),
        b"CREATE test ../DEMO-0042 housing",
        b"CREATE test DEMO-0042 housing extra",
        b"CREATE test DEMO-0042 housin\xff",
        oversized.as_slice(),
    ] {
        fixture.expect_denial("client", request, Reason::InvalidRequest);
    }
}

#[test]
fn shared_borrows_exclude_writers_without_spending_the_grant() {
    let fixture = Fixture::new();
    let first = fixture.broker().borrow_for_read("DEMO-0042").unwrap();
    let second = fixture.broker().borrow_for_read("DEMO-0042").unwrap();
    fixture.expect_denial("client", REQUEST, Reason::Busy);
    drop(first);
    fixture.expect_denial("client", REQUEST, Reason::Busy);
    drop(second);
    let result = fixture.broker().submit("client", REQUEST, |bytes| {
        assert_eq!(bytes, REQUEST);
        // The writer holds the record through the entire callback.
        assert!(matches!(
            fixture.broker().borrow_for_read("DEMO-0042"),
            Err(Reason::Busy)
        ));
        fixture.expect_denial("client", REQUEST, Reason::Busy);
        let _other = fixture.broker().borrow_for_read("DEMO-0043").unwrap();
        Ok(())
    });
    assert_eq!(result, Outcome::Created);
    drop(fixture.broker().borrow_for_read("DEMO-0042").unwrap());
    fixture.expect_denial("client", REQUEST, Reason::AlreadyUsed);
}

#[test]
fn a_broken_dispatcher_cannot_unspend_an_approval() {
    let fixture = Fixture::new();
    let panicked = std::panic::catch_unwind(|| {
        fixture.broker().submit("client", REQUEST, |_| panic!("driver stopped"))
    });
    assert!(panicked.is_err());
    fixture.expect_denial("client", REQUEST, Reason::AlreadyUsed);
    assert!(matches!(
        fixture.broker().borrow_for_read("DEMO-0042"),
        Err(Reason::Pending)
    ));
}

#[test]
fn unavailable_policy_and_bad_evidence_have_no_effect() {
    let fixture = Fixture::new();
    let controls = fixture.0.join("controls");
    fs::write(controls.join("DEMO-0042.review"), "benefits").unwrap();
    fixture.expect_denial("client", REQUEST, Reason::EvidenceMismatch);
    fs::write(
        controls.join("policy.stane"),
        source().replace("write exclusive", "write deny"),
    ).unwrap();
    fixture.expect_denial("client", REQUEST, Reason::PolicyDenied);
    fs::remove_file(controls.join("policy.stane")).unwrap();
    fixture.expect_denial("client", REQUEST, Reason::PolicyUnavailable);
    assert!(!fixture.0.join("state/DEMO-0042.intent").exists());
}

#[test]
fn invalid_or_missing_source_has_no_fallback() {
    let fixture = Fixture::new();
    for body in ["", "7 allow", "stane \"next\" policy Incomplete {}", "wrong"] {
        fs::write(fixture.0.join("controls/policy.stane"), body).unwrap();
        fixture.expect_denial("client", REQUEST, Reason::PolicyUnavailable);
        assert!(matches!(
            fixture.broker().borrow_for_read("DEMO-0042"),
            Err(Reason::PolicyUnavailable)
        ));
    }
    assert!(!fixture.0.join("state/DEMO-0042.intent").exists());
}

#[test]
fn policy_edit_invalidates_an_unchanged_revision_and_grant() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("controls/policy.stane"), format!("{}// revised\n", source())).unwrap();
    fixture.expect_denial("client", REQUEST, Reason::ApprovalMismatch);
    assert!(!fixture.0.join("state/DEMO-0042.intent").exists());
}

#[test]
fn read_mode_changes_at_runtime_without_rebuilding_the_broker() {
    let fixture = Fixture::new();
    let broker = fixture.broker();
    let path = fixture.0.join("controls/policy.stane");
    fs::write(&path, source().replace("read shared", "read exclusive")).unwrap();
    let held = broker.borrow_for_read("DEMO-0042").unwrap();
    assert!(matches!(broker.borrow_for_read("DEMO-0042"), Err(Reason::Busy)));
    drop(held);
    fs::write(path, source().replace("read shared", "read deny")).unwrap();
    assert!(matches!(
        broker.borrow_for_read("DEMO-0042"),
        Err(Reason::PolicyDenied)
    ));
}

#[test]
fn a_new_policy_controls_the_same_broker_and_dispatcher() {
    let fixture = Fixture::new();
    let broker = fixture.broker();
    let controls = fixture.0.join("controls");
    let wire = "QUEUE sandbox CASE-78 repairs";
    let dispatch = |bytes: &[u8]| {
        assert_eq!(bytes, wire.as_bytes());
        Ok(())
    };
    assert!(matches!(
        broker.submit("worker", wire.as_bytes(), |_| panic!("baseline should reject")),
        Outcome::Denied(_)
    ));
    let alternate = source()
        .replace("DEMO-####", "CASE-##")
        .replace("\"client\"", "\"worker\"")
        .replace("\"CREATE\"", "\"QUEUE\"")
        .replace("\"test\"", "\"sandbox\"")
        .replace("\"housing\"", "\"repairs\"");
    fs::write(controls.join("policy.stane"), &alternate).unwrap();
    fixture.expect_denial("client", REQUEST, Reason::InvalidRequest);
    fs::write(controls.join("CASE-78.grant"), format!("7 worker {wire}\n{alternate}")).unwrap();
    fs::write(controls.join("CASE-78.review"), "repairs").unwrap();
    assert_eq!(broker.submit("worker", wire.as_bytes(), dispatch), Outcome::Created);
    fixture.expect_denial("worker", wire.as_bytes(), Reason::AlreadyUsed);
}

#[test]
fn edited_policy_can_withhold_an_otherwise_valid_submission() {
    let fixture = Fixture::new();
    let policy = source().replace("review == category", "review == category && review == \"benefits\"");
    fs::write(fixture.0.join("controls/policy.stane"), &policy).unwrap();
    fs::write(
        fixture.0.join("controls/DEMO-0042.grant"),
        format!("7 client CREATE test DEMO-0042 housing\n{policy}"),
    ).unwrap();
    fixture.expect_denial("client", REQUEST, Reason::EvidenceMismatch);
    assert!(!fixture.0.join("state/DEMO-0042.intent").exists());
}

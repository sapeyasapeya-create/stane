//! Observe the messages and the fake tool independently of the runtime's report.
use stane::workflow::{init_lab, run_lab, Agents, KindOfReply, LocalAgents};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, io};

const SOURCE: &str = include_str!("fixtures/workflows/submit.stane");
const BRIEF: &str = "rent arrears";
const ID: &str = "DEMO-0042";
const PROPOSAL: &str = "PROPOSE DEMO-0042 housing rent";
const REVIEW: &str = "ACCEPT DEMO-0042 housing consistent";
const WIRE: &[u8] = b"CREATE test DEMO-0042 housing";

struct Lab {
    root: PathBuf,
    workflow: PathBuf,
    lab: PathBuf,
}

impl Lab {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("stane-run-{}-{n}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create lab root: {e}"),
            }
        };
        let fixture = Self {
            workflow: root.join("submit.stane"),
            lab: root.join("lab"),
            root,
        };
        fs::write(&fixture.workflow, source).unwrap();
        let policy = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/policies/referrals.stane");
        init_lab(&fixture.workflow, &policy, &fixture.lab).unwrap();
        fixture
    }

    fn created(&self, agents: &mut impl Agents) -> bool {
        run_lab(&self.workflow, &self.lab, ID, BRIEF, agents).unwrap().created()
    }

    fn check_outbox(&self, expected: usize) {
        let outbox = self.lab.join("outbox");
        let log = fs::read_to_string(outbox.join("attempts")).unwrap();
        assert_eq!(log.lines().count(), expected);
        if expected == 0 {
            assert!(!outbox.join(ID).try_exists().unwrap());
        } else {
            assert_eq!(fs::read(outbox.join(ID)).unwrap(), WIRE);
        }
        assert!(!outbox.join("DEMO-0043").try_exists().unwrap());
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        // Only a directory exclusively created by this fixture can reach Drop.
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct Script {
    calls: Vec<(String, KindOfReply, String)>,
    replies: [String; 3],
    during_review: Option<Box<dyn FnOnce()>>,
}

impl Script {
    fn accepting() -> Self {
        Self {
            calls: Vec::new(),
            replies: [PROPOSAL.into(), REVIEW.into(), REVIEW.into()],
            during_review: None,
        }
    }
}

impl Agents for Script {
    fn supports(&self, binding: &str) -> bool {
        matches!(binding, "intake" | "checker")
    }

    fn ask(&mut self, binding: &str, kind: KindOfReply, message: &str) -> io::Result<String> {
        let index = self.calls.len();
        self.calls.push((binding.into(), kind, message.into()));
        if index == 1 {
            if let Some(edit) = self.during_review.take() {
                edit();
            }
        }
        Ok(self.replies[index].clone())
    }
}

#[test]
fn each_agent_sees_the_brief_and_only_the_latest_reply() {
    let f = Lab::new(SOURCE);
    let mut agents = Script::accepting();
    assert!(f.created(&mut agents));
    let first = "REFERRAL DEMO-0042\nBRIEF rent arrears";
    assert_eq!(
        agents.calls,
        [
            ("intake".to_owned(), KindOfReply::Proposal, first.to_owned()),
            (
                "checker".to_owned(),
                KindOfReply::Review,
                format!("{first}\nPREVIOUS {PROPOSAL}"),
            ),
            (
                "intake".to_owned(),
                KindOfReply::Review,
                format!("{first}\nPREVIOUS {REVIEW}"),
            ),
        ]
    );
    f.check_outbox(1);
}

#[test]
fn local_agents_use_the_grant_once() {
    let f = Lab::new(SOURCE);
    assert!(f.created(&mut LocalAgents));
    assert!(!f.created(&mut LocalAgents));
    f.check_outbox(1);
}

#[test]
fn a_second_reference_gets_its_own_category_and_outbox_entry() {
    let f = Lab::new(SOURCE);
    let mut agents = Script::accepting();
    agents.replies = [
        "PROPOSE DEMO-0043 benefits claim".into(),
        "ACCEPT DEMO-0043 benefits consistent".into(),
        "ACCEPT DEMO-0043 benefits consistent".into(),
    ];
    let report = run_lab(&f.workflow, &f.lab, "DEMO-0043", "benefits claim", &mut agents).unwrap();
    assert!(report.created(), "{report}");
    let outbox = f.lab.join("outbox");
    assert_eq!(
        fs::read_to_string(outbox.join("DEMO-0043")).unwrap(),
        "CREATE test DEMO-0043 benefits"
    );
    assert!(!outbox.join(ID).try_exists().unwrap());
    assert_eq!(fs::read_to_string(outbox.join("attempts")).unwrap().lines().count(), 1);
}

#[test]
fn a_peer_rejection_stops_before_the_third_ask() {
    let f = Lab::new(SOURCE);
    let mut agents = Script::accepting();
    agents.replies[1] = "REJECT DEMO-0042 housing ambiguous".into();
    assert!(!f.created(&mut agents));
    assert_eq!(agents.calls.len(), 2);
    f.check_outbox(0);
}

#[test]
fn malformed_or_changed_replies_never_reach_the_tool() {
    for (index, reply) in [
        (0, "bad reply".to_owned()),
        (0, "CREATE test DEMO-0042 housing".into()),
        (0, format!("PROPOSE DEMO-0042 housing {}", "x".repeat(65_537))),
        (1, "ACCEPT DEMO-0043 housing consistent".into()),
        (1, "ACCEPT DEMO-0042 benefits consistent".into()),
        (2, "ACCEPT DEMO-0042 housing consistent extra".into()),
    ] {
        let f = Lab::new(SOURCE);
        let mut agents = Script::accepting();
        agents.replies[index] = reply;
        assert!(!f.created(&mut agents));
        assert_eq!(agents.calls.len(), index + 1);
        f.check_outbox(0);
    }
}

#[test]
fn unanimous_agents_cannot_override_independent_evidence() {
    let f = Lab::new(SOURCE);
    // Keep the grant and replies aligned so only the independent evidence differs.
    fs::write(f.lab.join("controls/DEMO-0042.review"), "benefits").unwrap();
    let mut agents = Script::accepting();
    assert!(!f.created(&mut agents));
    assert_eq!(agents.calls.len(), 3);
    f.check_outbox(0);
}

#[test]
fn revocation_during_the_review_prevents_dispatch() {
    for remove_grant in [true, false] {
        let f = Lab::new(SOURCE);
        let controls = f.lab.join("controls");
        let mut agents = Script::accepting();
        agents.during_review = Some(Box::new(move || {
            if remove_grant {
                fs::remove_file(controls.join("DEMO-0042.grant")).unwrap();
            } else {
                let path = controls.join("policy.stane");
                let policy = fs::read_to_string(&path).unwrap();
                let changed = policy.replace("revision 7", "revision 8");
                assert_ne!(policy, changed);
                fs::write(path, changed).unwrap();
            }
        }));
        assert!(!f.created(&mut agents));
        assert!(agents.during_review.is_none());
        if !remove_grant {
            assert_eq!(agents.calls.len(), 2, "recheck policy before the final ask");
        }
        f.check_outbox(0);
    }
}

#[test]
fn valid_source_edited_after_initialisation_loses_approval() {
    let f = Lab::new(SOURCE);
    fs::write(&f.workflow, SOURCE.replace("Submit", "Resubmit")).unwrap();
    let mut agents = Script::accepting();
    assert!(!f.created(&mut agents));
    assert!(agents.calls.is_empty());
    f.check_outbox(0);
}

#[test]
fn low_input_or_output_budget_blocks_the_tool() {
    // The third case admits all replies but leaves no room for a tool receipt.
    let replies = PROPOSAL.len() + 2 * REVIEW.len();
    for (current, low, calls) in [
        ("input 4096", "input 1".to_owned(), 0),
        ("output 2048", "output 1".to_owned(), 1),
        ("output 2048", format!("output {replies}"), 3),
    ] {
        let source = SOURCE.replace(current, &low);
        assert_ne!(source, SOURCE);
        let f = Lab::new(&source);
        let mut agents = Script::accepting();
        assert!(!f.created(&mut agents));
        assert_eq!(agents.calls.len(), calls);
        f.check_outbox(0);
    }
}

#[test]
fn execution_follows_a_shorter_renamed_program() {
    let source = SOURCE
        .replace("Submit", "Lodge")
        .replace("calls 4", "calls 3")
        .replace("let final = ask Intake<Review>(check)", "")
        .replace("assert accepted(final)", "")
        .replace("CreateTest(final)", "CreateTest(check)")
        .replace("Checker", "Verifier")
        .replace("CreateTest", "Send")
        .replace("draft", "candidate");
    let f = Lab::new(&source);
    let mut agents = Script::accepting();
    assert!(f.created(&mut agents));
    assert_eq!(agents.calls.len(), 2);
    f.check_outbox(1);
}

#[test]
fn raw_broker_submission_cannot_reuse_a_workflow_grant() {
    use stane::boundary::{Broker, Outcome, Reason};
    let f = Lab::new(SOURCE);
    let broker = Broker::new(f.lab.join("controls"), f.lab.join("state"));
    assert_eq!(
        broker.submit("client", WIRE, |_| panic!("raw dispatch")),
        Outcome::Denied(Reason::ApprovalMismatch)
    );
    f.check_outbox(0);
    assert!(f.created(&mut LocalAgents));
    f.check_outbox(1);
}

#[test]
fn unbound_agent_is_rejected_before_the_first_message() {
    let f = Lab::new(&SOURCE.replace("\"checker\"", "\"missing\""));
    let mut agents = Script::accepting();
    assert!(!f.created(&mut agents));
    assert!(agents.calls.is_empty());
    f.check_outbox(0);
}

#[test]
fn demo_cli_refuses_to_reset_a_used_lab() {
    use std::process::Command;
    let f = Lab::new(SOURCE);
    let exe = env!("CARGO_BIN_EXE_stane");
    let submit = || {
        Command::new(exe).arg("run").arg(&f.workflow).arg(&f.lab)
            .args([ID, BRIEF]).output().unwrap()
    };
    let success = submit();
    assert!(success.status.success(), "{:?}", success.stderr);
    let message = String::from_utf8(success.stdout).unwrap();
    assert!(message.contains("Checker -> ACCEPT DEMO-0042 housing"));
    assert!(message.contains("CreateTest -> Created"));
    let reset = Command::new(exe)
        .arg("init-demo").arg(&f.workflow)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/policies/referrals.stane"))
        .arg(&f.lab).output().unwrap();
    assert!(!reset.status.success());
    let replay = submit();
    assert_eq!(replay.status.code(), Some(3));
    assert!(String::from_utf8(replay.stdout).unwrap().contains("AlreadyUsed"));
    f.check_outbox(1);
}

#[test]
fn simultaneous_workflows_with_the_same_grant_only_dispatch_once() {
    use stane::boundary::{Outcome, Reason};
    use stane::workflow::Decision;
    use std::{sync::Barrier, thread};

    let f = Lab::new(SOURCE);
    let ready = Barrier::new(2);
    let decisions = thread::scope(|scope| {
        let submit = || {
            ready.wait();
            run_lab(&f.workflow, &f.lab, ID, BRIEF, &mut LocalAgents).unwrap().decision
        };
        let first = scope.spawn(submit);
        let second = submit();
        [first.join().unwrap(), second]
    });
    assert!(decisions.contains(&Decision::Tool(Outcome::Created)));
    assert!(decisions.iter().any(|d| matches!(d,
        Decision::Tool(Outcome::Denied(Reason::Busy | Reason::AlreadyUsed))
    )));
    f.check_outbox(1);
}

#[test]
fn a_shared_reader_blocks_the_write_without_spending_the_approval() {
    use stane::boundary::{Broker, Outcome, Reason};
    use stane::workflow::Decision;

    let f = Lab::new(SOURCE);
    let broker = Broker::new(f.lab.join("controls"), f.lab.join("state"));
    let guard = broker.borrow_for_read(ID).unwrap();
    let report = run_lab(&f.workflow, &f.lab, ID, BRIEF, &mut LocalAgents).unwrap();
    assert_eq!(report.turns.len(), 3);
    assert_eq!(report.decision, Decision::Tool(Outcome::Denied(Reason::Busy)));
    f.check_outbox(0);
    drop(guard);
    assert!(f.created(&mut LocalAgents));
    f.check_outbox(1);
}

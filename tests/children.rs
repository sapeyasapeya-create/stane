//! Observe the actual messages, ceilings and stopping point at the adapter.
use stane::program::Schema;
use stane::tasks::{compile, Adapter, Request};
use std::cell::Cell;
use std::io::{self, Write};
use std::process::Command;

const SOURCE: &str = include_str!("../examples/tasks/children.stane");
const ISSUE: &[u8] = br#""Private quote reference""#;
const PROPOSAL: &str = r#"new Proposal { amountPence: 18450, note: "Private location" }"#;
const FINDING: &str = "new Finding { withinLimit: true }";

struct Host<'a> {
    calls: Vec<(String, String, usize)>,
    checker: Option<&'a str>,
    during_check: Option<&'a dyn Fn()>,
    missing: bool,
}

impl Default for Host<'_> {
    fn default() -> Self {
        Self { calls: Vec::new(), checker: Some(FINDING), during_check: None, missing: false }
    }
}

impl Adapter for Host<'_> {
    fn supports(&self, agent: &str, input: &Schema, output: &Schema) -> bool {
        match (agent, input, output) {
            ("Reader", Schema::Text, Schema::Record { name, .. }) => name == "Proposal",
            ("Checker", Schema::Int, Schema::Record { name, .. }) =>
                !self.missing && name == "Finding",
            ("Reporter", Schema::Record { name, .. }, Schema::Bool) => name == "Finding",
            _ => false,
        }
    }

    fn ask(&mut self, request: Request<'_>, writer: &mut dyn Write) -> io::Result<()> {
        self.calls.push((request.agent.into(), request.input.into(), request.max_reply_bytes));
        let reply = match request.agent {
            "Reader" => PROPOSAL,
            "Checker" => {
                if let Some(callback) = self.during_check { callback(); }
                self.checker.ok_or_else(|| io::Error::other("private transport detail"))?
            }
            "Reporter" => "true",
            _ => panic!("unexpected agent"),
        };
        writer.write_all(reply.as_bytes())
    }
}

#[test]
fn root_fixture_follows_the_actual_agents_in_order() {
    let task = compile(SOURCE.as_bytes()).unwrap();
    assert_eq!(task.name(), "Decide");
    assert_eq!(task.call_count(), 3);
    assert_eq!(task.run_mock().unwrap(), "Decision.Review");
    let cli = Command::new(env!("CARGO_BIN_EXE_stane"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["task", "examples/tasks/children.stane"]).output().unwrap();
    assert!(cli.status.success(), "{cli:?}");
    assert_eq!(String::from_utf8(cli.stdout).unwrap().trim(), "Decision.Review");

    let mut host = Host::default();
    assert_eq!(task.run(ISSUE, &mut host).unwrap(), "Decision.Review");
    assert_eq!(host.calls, vec![
        ("Reader".into(), r#""Private quote reference""#.into(), 512),
        ("Checker".into(), "18450".into(), 128),
        ("Reporter".into(), FINDING.into(), 512 - PROPOSAL.len() - 128),
    ]);
}

#[test]
fn missing_deep_binding_stops_before_disclosure() {
    let task = compile(SOURCE.as_bytes()).unwrap();
    let mut host = Host { missing: true, ..Host::default() };
    assert!(task.run(ISSUE, &mut host).unwrap_err().starts_with("ST330"));
    assert!(host.calls.is_empty());
}

#[test]
fn parent_rejects_wrong_types_additional_fields_instructions_and_false_findings() {
    let task = compile(SOURCE.as_bytes()).unwrap();
    for reply in [
        "true",
        "new Finding { withinLimit: true, approved: true }",
        "new Finding { withinLimit: true } perform Pay()",
        "new Finding { withinLimit: false }",
    ] {
        let mut host = Host { checker: Some(reply), ..Host::default() };
        let mut owner = task.input_owner();
        owner.set(ISSUE).unwrap();
        assert!(owner.run(&mut host).unwrap_err().starts_with("ST320"));
        assert!(!owner.unresolved());
        assert_eq!(host.calls.len(), 2);
    }
}

#[test]
fn compiler_rejects_wrong_routes_extra_authority_and_overcommitment() {
    for (from, to) in [
        ("Checker.ask", "Checker.delegate"),
        ("Checker.ask", "Reporter.ask"),
        ("Checker.ask", "Checker.ask, Reporter.ask"),
        ("Checker.ask", "Checker.ask, Pay.perform"),
        ("Checker.ask", "Verify.delegate"),
        ("Verify.delegate", "Verify.ask"),
        ("Verify.delegate", "Verify.delegate, Verify.delegate"),
        ("Verify<Finding>", "Verify<Bool>"),
        ("minimise(proposal)", "proposal"),
        ("minimise(proposal)", "minimise(issue)"),
        ("minimise(proposal)", "reasonable(proposal)"),
        ("return checked(result)", "return checked(proposal)"),
        ("return checked(result)", "perform Pay(result) return checked(result)"),
        ("calls 1", "calls 2"),
        ("calls 3", "calls 2"),
        ("input 128", "input 513"),
        ("output 128", "output 513"),
        ("mock Decide", "mock Verify"),
        ("Checker =>", "Verify =>"),
        ("Verify.delegate, ", ""),
    ] {
        let bad = SOURCE.replace(from, to);
        assert_ne!(bad, SOURCE);
        assert!(compile(bad.as_bytes()).is_err(), "accepted {from} -> {to}");
    }
}

#[test]
fn an_entire_child_grant_must_fit_after_previous_calls() {
    for (from, to, count) in [
        ("input 512", "input 128", 1),
        ("output 512", "output 128", 1),
        ("input 128", "input 4", 1),
        ("output 128", "output 5", 2),
        // The child returned fewer bytes than its ceiling. The parent
        // cannot reclaim the difference to contact Reporter.
        ("output 512", "output 189", 2),
    ] {
        let task = compile(SOURCE.replace(from, to).as_bytes()).unwrap();
        let mut host = Host::default();
        let failure = task.run(ISSUE, &mut host).unwrap_err();
        assert!(failure.starts_with("ST310"), "{failure}");
        assert_eq!(host.calls.len(), count, "{to}");
    }
}

#[test]
fn a_changed_external_version_closes_every_view_and_stops_the_parent() {
    let task = compile(SOURCE.as_bytes()).unwrap();
    let mut owner = task.input_owner();
    owner.set(ISSUE).unwrap();
    let reader = owner.borrow().unwrap();
    let version = Cell::new(1);
    let change = || version.set(2);
    let mut host = Host { during_check: Some(&change), ..Host::default() };
    let failure = owner.run_checked(&mut host, || version.get() == 1).unwrap_err();
    assert!(failure.starts_with("ST331"));
    assert!(reader.read().is_err());
    assert!(owner.borrow().is_none());
    assert!(owner.unresolved());
    owner.set(ISSUE).unwrap();
    assert!(owner.run(&mut host).unwrap_err().starts_with("ST332"));
    assert_eq!(host.calls.len(), 2);
}

#[test]
fn cancellation_during_the_child_discards_its_reply_and_is_permanent() {
    let task = compile(SOURCE.as_bytes()).unwrap();
    let mut owner = task.input_owner();
    owner.set(ISSUE).unwrap();
    {
        let cancel = || {
            assert!(owner.unresolved());
            owner.cancel();
        };
        let mut host = Host { during_check: Some(&cancel), ..Host::default() };
        assert!(owner.run(&mut host).unwrap_err().starts_with("ST331"));
        assert_eq!(host.calls.len(), 2);
    }
    assert!(owner.unresolved());
    assert!(owner.set(ISSUE).is_err());
    assert!(owner.borrow().is_none());
}

#[test]
fn lost_reply_leaves_an_unresolved_attempt_even_after_reset() {
    let task = compile(SOURCE.as_bytes()).unwrap();
    let mut owner = task.input_owner();
    owner.set(ISSUE).unwrap();
    let mut host = Host { checker: None, ..Host::default() };
    let failure = owner.run(&mut host).unwrap_err();
    assert!(failure.starts_with("ST330") && !failure.contains("private"));
    assert!(owner.unresolved());
    owner.set(ISSUE).unwrap();
    host.checker = Some(FINDING);
    assert!(owner.run(&mut host).unwrap_err().starts_with("ST332"));
    assert!(owner.unresolved());
    assert_eq!(host.calls.len(), 2);
}

const CHAIN: &str = r#"stane "next"
fn keep(n: Int) -> Int { return n }
agent Echo(Int) -> Int
child Leaf(x: Int) -> Int {
    allow { Echo.ask }
    budget { calls 1 input 1 output 1 }
    let y = ask Echo<Int>(x)
    return keep(y)
}
child Middle(x: Int) -> Int {
    allow { Leaf.delegate }
    budget { calls 1 input 1 output 1 }
    let y = delegate Leaf<Int>(x)
    return keep(y)
}
task Root(x: Int) -> Int {
    allow { Middle.delegate }
    budget { calls 1 input 1 output 1 }
    let y = delegate Middle<Int>(x)
    return keep(y)
}
mock Root(1) { Echo => 2 }
"#;

#[test]
fn nested_children_use_one_root_mock_and_each_child_has_a_single_parent() {
    let task = compile(CHAIN.as_bytes()).unwrap();
    assert_eq!(task.call_count(), 1);
    assert_eq!(task.run_mock().unwrap(), "2");
    let two_parents = CHAIN.replace("Middle.delegate", "Leaf.delegate, Middle.delegate")
        .replace("let y = delegate Middle<Int>(x)",
                 "let z = delegate Leaf<Int>(x) let y = delegate Middle<Int>(z)")
        .replace("calls 1 input 1 output 1", "calls 2 input 2 output 2");
    assert!(compile(two_parents.as_bytes()).is_err());
    let unused = CHAIN.replace("allow { Middle.delegate }", "allow { Echo.ask }")
        .replace("delegate Middle<Int>(x)", "ask Echo<Int>(x)");
    assert!(compile(unused.as_bytes()).is_err());
    let recursion = CHAIN.replace("Leaf.delegate", "Middle.delegate")
        .replace("delegate Leaf<Int>(x)", "delegate Middle<Int>(x)");
    assert!(compile(recursion.as_bytes()).is_err());
}

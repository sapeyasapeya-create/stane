//! Decision programs run without a lab, grants, models or tool adapters.
use stane::program::compile;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, io};

const CORE: &str = r#"stane "next"
type Case { score: Int, ready: Bool }
enum Choice { Allow, Hold, Deny }
fn ok(n: Int, ready: Bool) -> Bool { return ready && n >= 80 }
fn choose(c: Case) -> Choice {
    if !c.ready {
        return Choice.Deny
    } else {
        if ok(c.score, c.ready) { return Choice.Allow }
    }
    return Choice.Hold
}
workflow Decide(c: Case) -> Choice { return choose(c) }
"#;

const CASE: &str = "new Case { score: 80, ready: true }";
const FIRST: &str = r#"test "exact threshold" {
    let c = new Case { score: 80, ready: true }
    assert Decide(c) == Choice.Allow
}
"#;

const MATCH: &str = r#"fn admitted(x: Choice) -> Bool {
    match x {
        Choice.Allow => { return true }
        Choice.Hold => { return false }
        Choice.Deny => { return false }
    }
}
"#;

fn with_match() -> String {
    CORE.replace("workflow Decide", &format!("{MATCH}workflow Decide"))
}

fn rejects_edits(source: &str, edits: &[(&str, &str)]) {
    compile(source.as_bytes()).expect("the unmodified program must compile");
    for &(from, to) in edits {
        let edited = source.replacen(from, to, 1);
        assert_ne!(source, edited, "missing test fragment {from}");
        assert!(compile(edited.as_bytes()).is_err(), "accepted:\n{edited}");
    }
}

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("stane-decisions-{}-{id}", std::process::id());
            let path = std::env::temp_dir().join(name);
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create temporary directory: {e}"),
            }
        }
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn cli(&self, args: &[&str], expected: i32) -> String {
        let result = Command::new(env!("CARGO_BIN_EXE_stane"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let stdout = String::from_utf8(result.stdout).unwrap();
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(expected), "{args:?}\n{stdout}\n{stderr}");
        format!("{stdout}\n{stderr}")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn eval_covers_the_boundary_and_the_early_return() {
    let files = Sandbox::new();
    files.write("rules.stane", CORE);
    for (score, ready, expected) in [
        (79, true, "Choice.Hold"),
        (80, true, "Choice.Allow"),
        (81, true, "Choice.Allow"),
        (81, false, "Choice.Deny"),
    ] {
        let input = format!("new Case {{ score: {score}, ready: {ready} }}");
        files.write("case.txt", &input);
        let output = files.cli(&["eval", "rules.stane", "Decide", "case.txt"], 0);
        assert_eq!(output.trim(), expected);
    }
}

#[test]
fn eval_requires_one_typed_literal_and_a_known_entry() {
    let files = Sandbox::new();
    files.write("rules.stane", CORE);
    for input in [
        "new Case { score: 80 }",
        "new Case { score: 80, ready: 1 }",
        "new Case { score: 80, score: 79, ready: true }",
        "new Case { score: 80, ready: ok(80, true) }",
        "new Case { score: 80, ready: true } assert true",
    ] {
        files.write("case.txt", input);
        files.cli(&["eval", "rules.stane", "Decide", "case.txt"], 2);
    }
    files.write("case.txt", CASE);
    files.cli(&["eval", "rules.stane", "Absent", "case.txt"], 2);
}

#[test]
fn exhaustive_match_returns_the_correct_value_for_every_variant() {
    let files = Sandbox::new();
    let checks = r#"test "three match arms" {
        assert admitted(Choice.Allow)
        assert !admitted(Choice.Hold)
        assert !admitted(Choice.Deny)
    }"#;
    files.write("arms.stane", &format!("{}{checks}", with_match()));
    let output = files.cli(&["test", "arms.stane"], 0);
    assert!(output.contains("three match arms"), "{output}");
}

#[test]
fn passing_native_tests_run_in_each_named_file() {
    let files = Sandbox::new();
    files.write("one.stane", &format!("{CORE}{FIRST}"));
    let second = FIRST
        .replace("exact threshold", "not ready")
        .replace("ready: true", "ready: false")
        .replace("Choice.Allow", "Choice.Deny");
    files.write("two.stane", &format!("{CORE}{second}"));
    let output = files.cli(&["test", "one.stane", "two.stane"], 0);
    for name in ["exact threshold", "not ready"] {
        assert!(output.contains(name), "{output}");
    }
}

#[test]
fn failed_assertions_report_their_location_and_later_tests_still_run() {
    let files = Sandbox::new();
    let failure = r#"test "wrong threshold" { assert !ok(80, true) }"#;
    let source = format!("{CORE}{failure}\n{FIRST}");
    files.write("mixed.stane", &source);
    let output = files.cli(&["test", "mixed.stane"], 1);
    let line = CORE.lines().count() + 1;
    assert!(output.contains("wrong threshold"), "{output}");
    assert!(output.contains("exact threshold"), "{output}");
    assert!(output.contains("mixed.stane"), "{output}");
    assert!(
        output.contains(&format!(":{line}")) || output.contains(&format!("line {line}")),
        "expected failing line {line} in {output}"
    );
}

#[test]
fn test_distinguishes_invalid_or_empty_suites_from_assertion_failures() {
    let files = Sandbox::new();
    files.write("empty.stane", CORE);
    files.write("bad.stane", &format!("{CORE}test \"broken\" {{ assert }}"));
    files.cli(&["test", "empty.stane"], 2);
    files.cli(&["test", "bad.stane"], 2);
}

#[test]
fn every_reachable_path_returns_the_declared_type() {
    rejects_edits(CORE, &[
        ("return Choice.Hold", ""),
        ("return Choice.Deny", "return false"),
        ("return choose(c)", ""),
        ("return choose(c)", "return c.score"),
    ]);
}

#[test]
fn branches_assertions_and_boolean_operators_require_bool() {
    rejects_edits(&format!("{CORE}{FIRST}"), &[
        ("if !c.ready", "if c.score"),
        ("ready && n >= 80", "n && ready"),
        ("assert Decide(c) == Choice.Allow", "assert Decide(c)"),
    ]);
}

#[test]
fn function_calls_check_arity_argument_types_and_resolution() {
    rejects_edits(CORE, &[
        ("ok(c.score, c.ready)", "ok(c.score)"),
        ("ok(c.score, c.ready)", "ok(c.score, c.ready, true)"),
        ("ok(c.score, c.ready)", "ok(c.ready, c.score)"),
        ("choose(c)", "missing(c)"),
    ]);
}

#[test]
fn neither_direct_nor_mutual_recursion_is_admitted() {
    rejects_edits(CORE, &[
        ("ready && n >= 80", "ok(n, ready)"),
        (
            "return ready && n >= 80",
            "return back(n, ready) } fn back(n: Int, b: Bool) -> Bool { return ok(n, b)",
        ),
    ]);
}

#[test]
fn variants_declarations_and_local_names_must_be_unique() {
    rejects_edits(&format!("{CORE}{FIRST}"), &[
        ("Allow, Hold, Deny", "Allow, Hold, Deny, Hold"),
        ("fn ok", "enum Choice { Yes, No } fn ok"),
        ("fn choose", "fn ok(n: Int, b: Bool) -> Bool { return b } fn choose"),
        ("assert Decide(c)", "let c = new Case { score: 1, ready: true } assert Decide(c)"),
        ("let c =", "let budget = new Case { score: 1, ready: true } let c ="),
    ]);
}

#[test]
fn equally_spelled_variants_of_different_enums_remain_distinct() {
    let source = CORE.replace("fn ok", "enum Other { Allow, Hold, Deny } fn ok");
    rejects_edits(&format!("{source}{FIRST}"), &[
        ("return Choice.Allow", "return Other.Allow"),
        ("Decide(c) == Choice.Allow", "Decide(c) == Other.Allow"),
        ("return Choice.Hold", "return Choice.Absent"),
    ]);
}

#[test]
fn bindings_inside_one_branch_are_not_visible_after_it_or_in_its_sibling() {
    let source = CORE.replace("return Choice.Deny", "let blocked = Choice.Deny return blocked");
    rejects_edits(&source, &[
        ("return Choice.Allow", "return blocked"),
        ("return Choice.Hold", "return blocked"),
    ]);
}

#[test]
fn code_after_an_unconditional_return_is_rejected() {
    rejects_edits(CORE, &[
        ("return Choice.Hold", "return Choice.Hold return Choice.Allow"),
        ("return choose(c)", "return choose(c) return Choice.Deny"),
        ("if ok(c.score, c.ready) { return Choice.Allow }", "return Choice.Allow"),
    ]);
}

#[test]
fn match_requires_one_arm_per_variant_of_the_scrutinee() {
    let source = with_match().replace("fn ok", "enum Other { Allow, Hold, Deny } fn ok");
    rejects_edits(&source, &[
        ("Choice.Hold => { return false }", ""),
        ("Choice.Hold =>", "Choice.Hold => { return false } Choice.Hold =>"),
        ("Choice.Deny =>", "Other.Deny =>"),
        ("Choice.Deny =>", "Choice.Unknown =>"),
    ]);
}

// Keep the agent, tool and arguments well typed so purity is the only obstacle.
fn known_effects() -> String {
    let effects = r#"agent Advisor(c: Case) -> Memo {
        return new Memo { ticket: "CASE-0001", queue: "safe" }
    }
    tool Save(m: Memo) -> Receipt = managed("reports/publish") key ticket category queue
    "#;
    let note = r#"let note = new Memo { ticket: "CASE-0001", queue: "safe" }"#;
    format!("{CORE}{FIRST}")
        .replace("enum Choice", "type Memo { ticket: Text, queue: Text }\nenum Choice")
        .replace("fn ok", &format!("{effects}fn ok"))
        .replace("return Choice.Hold", &format!("{note} return Choice.Hold"))
        .replace("assert Decide(c)", &format!("{note} assert Decide(c)"))
}

#[test]
fn pure_functions_cannot_ask_agents_or_perform_tools() {
    rejects_edits(&known_effects(), &[
        ("return Choice.Hold", "let a = ask Advisor<Memo>(c) return Choice.Hold"),
        ("return Choice.Hold", "let r = perform Save(note) return Choice.Hold"),
    ]);
}

#[test]
fn native_test_bodies_cannot_ask_agents_or_perform_tools() {
    rejects_edits(&known_effects(), &[
        ("assert Decide(c)", "let a = ask Advisor<Memo>(c) assert Decide(c)"),
        ("assert Decide(c)", "let r = perform Save(note) assert Decide(c)"),
    ]);
}

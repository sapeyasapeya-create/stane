//! The lessons' examples and deliberate mistakes are part of the test suite.
use stane::program::{compile, EvalError};

const FIRST: &str = include_str!("../docs/guides/decisions.md");
const SECOND: &str = include_str!("../docs/guides/test-decisions.md");

fn block<'a>(doc: &'a str, label: &str) -> &'a str {
    doc.split_once(&format!("```{label}\n")).unwrap().1.split_once("\n```").unwrap().0
}

#[test]
fn both_lessons_run_the_extracted_decision_and_all_assertions() {
    let input = block(FIRST, "input");
    for guide in [FIRST, SECOND] {
        let p = compile(block(guide, "stane").as_bytes()).unwrap();
        assert_eq!(p.evaluate("Decide", Some(input.as_bytes())).unwrap(), "Choice.Allow");
        let tests = p.run_tests();
        assert_eq!(tests.len(), 3);
        for case in tests {
            assert!(case.failure.is_none(), "{case:?}");
        }
    }
}

#[test]
fn a_changed_threshold_compiles_but_fails_its_boundary_test() {
    let source = block(FIRST, "stane").replace("score >= 80", "score > 80");
    let p = compile(source.as_bytes()).unwrap();
    let input = block(FIRST, "input");
    assert_eq!(p.evaluate("Decide", Some(input.as_bytes())).unwrap(), "Choice.Hold");
    let tests = p.run_tests();
    assert_eq!(tests[0].failure.as_ref().unwrap().code, "ST201");
    assert!(tests[1..].iter().all(|case| case.failure.is_none()));
}

#[test]
fn missing_and_wrong_match_arms_fail_at_different_stages() {
    let source = block(SECOND, "stane");
    let partial = source.replace("Choice.Deny => { return false }", "");
    assert!(compile(partial.as_bytes()).unwrap_err().message.contains("Choice.Deny"));
    let changed = source.replace("Choice.Hold => { return true }", "Choice.Hold => { return false }");
    let p = compile(changed.as_bytes()).unwrap();
    assert_eq!(p.run_tests()[1].failure.as_ref().unwrap().code, "ST201");
}

#[test]
fn enums_in_record_fields_and_typed_locals_keep_their_identity() {
    let p = compile(br#"stane "next"
        enum Verdict { Accept, Hold }
        type Review { verdict: Verdict }
        fn choose(x: Bool) -> Review {
            if x { return new Review { verdict: Verdict.Accept } }
            return new Review { verdict: Verdict.Hold }
        }
        fn decide(x: Bool) -> Verdict {
            let v: Verdict = choose(x).verdict
            return v
        }
        workflow Recheck(r: Review) -> Verdict { return r.verdict }
        test "example" { assert decide(true) == Verdict.Accept }
    "#).unwrap();
    assert_eq!(p.evaluate("decide", Some(b"false")).unwrap(), "Verdict.Hold");
    let arg = b"new Review { verdict: Verdict.Accept }";
    assert_eq!(p.evaluate("Recheck", Some(arg)).unwrap(), "Verdict.Accept");
    assert!(matches!(p.evaluate("Recheck", Some(b"new Review { verdict: decide(true) }")),
        Err(EvalError::Input(_))));
    assert!(p.run_tests()[0].failure.is_none());
}

#[test]
fn every_test_must_actually_make_an_assertion() {
    let p = compile(br#"stane "next"
        test "empty" {}
        test "unreached" { if false { assert false } }
        test "reached" { assert true }
    "#).unwrap();
    let results = p.run_tests();
    assert_eq!(results.iter().filter(|t| t.failure.is_some()).count(), 2);
    assert!(results[2].failure.is_none());
}

#[test]
fn bounded_work_and_short_circuiting_apply_to_nested_calls() {
    let mut src = String::from("stane \"next\" fn f0() -> Bool { return true }\n");
    for n in 1..=15 {
        let m = n - 1;
        src.push_str(&format!("fn f{n}() -> Bool {{ return f{m}() && f{m}() }}\n"));
    }
    src.push_str("test \"limited\" { assert f15() } test \"later\" { assert true || f15() }");
    let p = compile(src.as_bytes()).unwrap();
    let results = p.run_tests();
    assert_eq!(results[0].failure.as_ref().unwrap().code, "ST200");
    assert!(results[1].failure.is_none());
}

#[test]
fn tour_invoice_sample_and_the_one_unit_change_are_executable() {
    let doc = include_str!("../docs/guides/quick-tour.md");
    let (guards, lessons) = doc.split_once("## Make a decision without calling a tool").unwrap();
    let case = include_str!("../examples/guards/close.stane");
    assert!(case.contains(block(guards, "stane")));
    assert!(compile(case.as_bytes()).unwrap().run_tests().iter().all(|t| t.failure.is_none()));
    let snippet = block(lessons, "stane");
    let example = include_str!("fixtures/decisions/invoice.stane");
    assert!(example.starts_with(snippet));
    let program = compile(snippet.as_bytes()).unwrap();
    let input = include_str!("fixtures/decisions/invoice.txt");
    for (data, expected) in [
        (input.to_owned(), "Decision.Approve"),
        (input.replace("5000", "5001"), "Decision.HumanReview"),
    ] {
        assert_eq!(program.evaluate("Decide", Some(data.as_bytes())).unwrap(), expected);
    }
    let tests = program.run_tests();
    assert_eq!(tests.len(), 1);
    assert!(tests[0].failure.is_none());
}

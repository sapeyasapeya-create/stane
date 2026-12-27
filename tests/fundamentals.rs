//! M6 conformance through the same compiler, evaluator and CLI as real programs.
use stane::program::{compile, EvalError, Program};
use std::process::Command;

const FEES: &str = include_str!("fixtures/apps/fees/main.stane");

fn module(declarations: &str) -> Program {
    let source = format!("stane \"next\"\n{declarations}");
    compile(source.as_bytes()).unwrap_or_else(|e| panic!("{e:?}\n{source}"))
}

fn rejects(declarations: &str) {
    let source = format!("stane \"next\"\n{declarations}");
    assert!(compile(source.as_bytes()).is_err(), "accepted:\n{source}");
}

fn program_error(result: Result<String, EvalError>) -> stane::Diagnostic {
    match result {
        Err(EvalError::Program(d)) => d,
        other => panic!("expected a program failure, got {other:?}"),
    }
}

#[test]
fn checked_arithmetic_respects_precedence_and_signed_integer_semantics() {
    for (expression, expected) in [
        ("2 + 3 * 4 - 1", 13),
        ("(2 + 3) * 4", 20),
        ("20 - 5 - 2", 13),
        ("24 / 3 / 2", 4),
        ("-7 / 3", -2),
        ("-7 % 3", -1),
        ("7 / -3", -2),
        ("7 % -3", 1),
        ("-(6 - 9) * 2", 6),
        ("-9223372036854775807 - 1", i64::MIN),
    ] {
        let p = module(&format!("fn calc() -> Int {{ return {expression} }}"));
        assert_eq!(p.evaluate("calc", None).unwrap(), expected.to_string(), "{expression}");
    }
}

#[test]
fn overflow_and_zero_divisors_stop_evaluation_instead_of_wrapping() {
    for (expression, argument) in [
        ("x + 1", i64::MAX),
        ("x - 1", i64::MIN),
        ("x * 2", i64::MAX),
        ("-x", i64::MIN),
        ("x / -1", i64::MIN),
        ("x % -1", i64::MIN),
        ("1 / x", 0),
        ("1 % x", 0),
    ] {
        let p = module(&format!("fn calc(x: Int) -> Int {{ return {expression} }}"));
        let failure = program_error(p.evaluate("calc", Some(argument.to_string().as_bytes())));
        assert_eq!(failure.code, "ST202", "{expression}");
    }
}

#[test]
fn boolean_words_short_circuit_and_not_applies_to_the_comparison() {
    let p = module(r#"
        fn safe(n: Int) -> Bool { return n != 0 and 100 / n >= 5 }
        test "precedence" {
            assert not 1 + 2 == 4
            assert true or false and false
            assert not true or true
            assert not safe(0) and safe(20)
            assert true or 1 % 0 == 0
        }
    "#);
    let cases = p.run_tests();
    assert_eq!(cases.len(), 1);
    assert!(cases[0].failure.is_none(), "{cases:?}");
    for expr in ["true + 1", "-false", "3 * \"4\"", "not 1", "true and 1", "1 < 2 < 3"] {
        rejects(&format!("fn invalid() -> Bool {{ let value = {expr} return true }}"));
    }
}

#[test]
fn unchanged_fees_application_runs_through_the_cli_and_evaluator() {
    let result = Command::new(env!("CARGO_BIN_EXE_stane"))
        .args(["test", "tests/fixtures/apps/fees/main.stane"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(String::from_utf8(result.stdout).unwrap().contains("1 passed, 0 failed"));

    let p = compile(FEES.as_bytes()).unwrap();
    let orders = b"[new Order { unitPence: 250, count: 3 }, new Order { count: 2, unitPence: 75 }]";
    assert_eq!(p.evaluate("main", Some(orders)).unwrap(), "900");
    assert_eq!(p.evaluate("main", Some(b"[]")).unwrap(), "0");
    for row in [
        "[new Order { unitPence: -1, count: 1 }]",
        "[new Order { unitPence: 20, count: 0 }]",
    ] {
        assert_eq!(program_error(p.evaluate("main", Some(row.as_bytes()))).code, "ST201");
    }
    let overflow = b"[new Order { unitPence: 9223372036854775807, count: 2 }]";
    program_error(p.evaluate("main", Some(overflow)));
}

#[test]
fn the_entire_list_is_checked_before_the_first_iteration() {
    let p = compile(FEES.as_bytes()).unwrap();
    let row = "new Order { unitPence: 2, count: 3 }";
    let hundred = vec![row; 100].join(", ");
    let exact = format!("[{hundred}]");
    assert_eq!(p.evaluate("main", Some(exact.as_bytes())).unwrap(), "600");
    // Running the first row would fail price's assertion. A limit refusal must win.
    let oversized = format!("[new Order {{ unitPence: 2, count: 0 }}, {hundred}]");
    let failure = program_error(p.evaluate("main", Some(oversized.as_bytes())));
    assert_eq!(failure.code, "ST203", "{failure:?}");

    let first = module("fn first(xs: List<Int>) -> Int {
        for x in xs limit 1 { return x }
        return 0
    }");
    assert_eq!(first.evaluate("first", Some(b"[7]")).unwrap(), "7");
    program_error(first.evaluate("first", Some(b"[7, 9]")));
}

#[test]
fn external_lists_only_accept_literals_of_the_declared_element_type() {
    let p = compile(FEES.as_bytes()).unwrap();
    for data in [
        "[false]",
        "[new Order { unitPence: 2 + 3, count: 4 }]",
        "[new Order { unitPence: 2, count: 4 }, main([])]",
        "[new Order { unitPence: 2, count: 4, count: 5 }]",
        "[new Order { unitPence: 2 }]",
        "[new Order { unitPence: 2, count: true }]",
        "[[new Order { unitPence: 2, count: 4 }]]",
        "[] assert true",
    ] {
        let result = p.evaluate("main", Some(data.as_bytes()));
        assert!(matches!(result, Err(EvalError::Input(_))), "{data}: {result:?}");
    }
}

#[test]
fn empty_lists_get_their_type_from_annotations_arguments_or_returns() {
    let p = module(r#"
        fn empty() -> List<Int> { return [] }
        fn copy(xs: List<Int>) -> List<Int> { return xs }
        test "empty lists have a known element type" {
            let none: List<Int> = []
            assert copy([]) == none
            assert copy([2, 1]) != copy([1, 2])
            assert empty() == none
        }
    "#);
    assert_eq!(p.evaluate("copy", Some(b"[]")).unwrap(), "[]");
    let cases = p.run_tests();
    assert_eq!(cases.len(), 1);
    assert!(cases[0].failure.is_none(), "{cases:?}");
    for invalid in [
        "fn f(xs: List[Int]) -> Int { return 1 }",
        "fn f() -> List[Int] { return [1] }",
        "fn f() -> Bool { let xs: List[Int] = [] return true }",
        "fn f() -> Bool { let xs = [] return true }",
        "fn f() -> List<Int> { return [1, false] }",
        "fn f() -> List<Int> { return [true] }",
        "fn f(xs: List<List<Int>>) -> List<Int> { return xs }",
        "type Row { xs: List<Row> } fn f() -> Bool { return true }",
        "enum A { Yes } enum B { Yes } fn f() -> List<A> { return [A.Yes, B.Yes] }",
    ] {
        rejects(invalid);
    }
}

#[test]
fn updates_survive_nested_scopes_and_loop_locals_are_fresh() {
    let p = module(r#"
        enum Vote { Yes, No }
        fn collect(votes: List<Vote>) -> Int {
            var total: Int = 0
            for vote in votes limit 65536 {
                let previous = total * 10
                match vote {
                    Vote.Yes => { if true { set total = previous + 1 } }
                    Vote.No => { set total = previous + 2 }
                }
            }
            return total
        }
        test "ordered votes" { assert collect([Vote.No, Vote.Yes]) == 21 }
    "#);
    let votes = b"[Vote.Yes, Vote.No, Vote.Yes]";
    assert_eq!(p.evaluate("collect", Some(votes)).unwrap(), "121");
    assert_eq!(p.evaluate("collect", Some(b"[]")).unwrap(), "0");
    assert!(p.run_tests()[0].failure.is_none());
}

#[test]
fn rebinding_the_source_list_does_not_change_an_active_iteration() {
    let p = module(r#"
        test "snapshot" {
            var items = [3, 4]
            var total = 0
            for item in items limit 2 {
                set items = [8]
                set total = total + item
            }
            assert total == 7
            assert items == [8]
        }
    "#);
    let cases = p.run_tests();
    assert_eq!(cases.len(), 1);
    assert!(cases[0].failure.is_none(), "{cases:?}");
}

#[test]
fn immutable_shadowed_and_out_of_scope_bindings_cannot_be_updated() {
    for statement in [
        "let n = 1 set n = 2",
        "set xs = [2]",
        "set unknown = 2",
        "var n = 1 set n = false",
        "var n = 1 if true { let n = 2 }",
        "if true { var n = 0 } set n = 1",
        "for n in xs limit 2 { set n = 1 }",
        "for n in xs limit 2 { var t = n } set t = 1",
        "for n in xs limit 2 { assert n > 0 } assert n > 0",
        "let n = 1 for n in xs limit 2 { assert n == 1 }",
    ] {
        rejects(&format!("fn f(xs: List<Int>) -> Bool {{ {statement} return true }}"));
    }
}

#[test]
fn loops_need_a_literal_limit_a_list_and_a_fallback_return() {
    for body in [
        "for x in xs { return x } return 0",
        "for x in xs limit 0 { return x } return 0",
        "for x in xs limit 65537 { return x } return 0",
        "let n = 1 for x in xs limit n { return x } return 0",
        "for x in 1 limit 1 { return x } return 0",
        "for x in xs limit 1 { return x }",
    ] {
        rejects(&format!("fn f(xs: List<Int>) -> Int {{ {body} }}"));
    }
}

#[test]
fn iteration_cannot_multiply_the_runtime_budget() {
    let p = module("fn visits(xs: List<Int>) -> Int {
        var seen = 0
        for a in xs limit 100 {
            for b in xs limit 100 {
                set seen = seen + 1
            }
        }
        return seen
    }");
    let full = format!("[{}]", vec!["1"; 100].join(","));
    let d = program_error(p.evaluate("visits", Some(full.as_bytes())));
    assert_eq!(d.code, "ST200");
    assert!(d.start > 0, "report the active loop, not the file header");
    assert_eq!(p.evaluate("visits", Some(b"[1, 2]")).unwrap(), "4");
}

#[test]
fn managed_workflows_keep_an_explicit_linear_call_sequence() {
    let managed = include_str!("fixtures/programs/build/module.stane");
    compile(managed.as_bytes()).unwrap();
    for fragment in [
        "var n = 1 set n = 2",
        "for n in [1, 2] limit 2 { assert n > 0 }",
    ] {
        let edited = managed.replace(
            "assert verdict.approved",
            &format!("{fragment} assert verdict.approved"),
        );
        assert_ne!(edited, managed);
        assert!(compile(edited.as_bytes()).is_err(), "accepted {fragment}");
    }
}

#[test]
fn initialisers_run_in_source_order_while_rendered_fields_stay_sorted() {
    let source = r#"stane "next"
type Pair { z: Int, a: Int }
fn pair(n: Int) -> Pair {
    return new Pair { z: 10 / n, a: 9223372036854775807 + 1 }
}
fn ok() -> Pair { return new Pair { z: 1, a: 2 } }"#;
    let p = compile(source.as_bytes()).unwrap();
    let first = program_error(p.evaluate("pair", Some(b"0")));
    assert_eq!(first.start, source.find('/').unwrap());
    let second = program_error(p.evaluate("pair", Some(b"1")));
    assert_eq!(second.start, source.find('+').unwrap());
    assert_eq!(p.evaluate("ok", None).unwrap(), "new Pair { a: 2, z: 1 }");
}

#[test]
fn the_published_lesson_reproduces_the_total_and_errors() {
    let lesson = include_str!("../docs/guides/fundamentals.md");
    let data = include_str!("fixtures/apps/fees/orders.txt");
    assert!(lesson.contains(FEES.trim_end()));
    assert!(lesson.contains(data));
    let p = compile(FEES.as_bytes()).unwrap();
    assert_eq!(p.evaluate("main", Some(data.as_bytes())).unwrap(), "900");
    let invalid = data.replace("count: 3", "count: 0");
    assert_eq!(program_error(p.evaluate("main", Some(invalid.as_bytes()))).code, "ST201");
    let short = compile(FEES.replace("limit 100", "limit 1").as_bytes()).unwrap();
    assert_eq!(program_error(short.evaluate("main", Some(invalid.as_bytes()))).code, "ST203");
    let large = data.replace("250", "9223372036854775807");
    assert_eq!(program_error(p.evaluate("main", Some(large.as_bytes()))).code, "ST202");
    assert!(compile(FEES.replace("var total", "let total").as_bytes()).is_err());
}

#[test]
fn correcting_the_quoted_line_still_requires_independent_verification() {
    let p = compile(include_bytes!("fixtures/programs/review-batch/check.stane")).unwrap();
    let data = include_str!("fixtures/programs/review-batch/input.txt");
    let fixed = data.replace("151", "150");
    let verified = fixed.replace("false", "true");
    for (input, answer) in [
        (data, "Decision.Reject"),
        (fixed.as_str(), "Decision.Hold"),
        (verified.as_str(), "Decision.Accept"),
        ("[]", "Decision.Reject"),
    ] {
        assert_eq!(p.evaluate("evaluate", Some(input.as_bytes())).unwrap(), answer);
    }
}

#[test]
fn the_braced_tour_example_runs_and_reports_the_right_total() {
    let doc = include_str!("../docs/guides/quick-tour.md");
    let snippet = include_str!("../examples/syntax/braces.stane");
    assert!(doc.contains(snippet.trim_end()));
    let p = compile(snippet.as_bytes()).unwrap();
    assert_eq!(p.evaluate("total", Some(b"[750, 150]")).unwrap(), "900");
    let cases = p.run_tests();
    assert_eq!(cases.len(), 1);
    assert!(cases[0].failure.is_none());
}

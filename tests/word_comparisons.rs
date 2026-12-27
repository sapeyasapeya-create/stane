//! Word comparisons share the symbolic operators' type rules and evaluator.
use stane::program::{compile, Program};
use stane::Diagnostic;

fn expression(expr: &str) -> Result<Program, Diagnostic> {
    compile(format!("stane \"next\"\nfn check() -> Bool {{ return {expr} }}").as_bytes())
}

fn run_native(body: &str) {
    let program = compile(format!("stane \"next\"\n{body}").as_bytes()).unwrap();
    let tests = program.run_tests();
    assert_eq!(tests.len(), 1);
    assert!(tests[0].failure.is_none(), "{tests:?}");
}

#[test]
fn all_six_spellings_match_symbols_below_at_and_above_the_boundary() {
    for (word, symbol) in [
        ("is", "=="),
        ("is not", "!="),
        ("is at least", ">="),
        ("is at most", "<="),
        ("is above", ">"),
        ("is below", "<"),
    ] {
        for n in [-2, -1, 0] {
            let evaluate = |op: &str| {
                expression(&format!("{n} {op} -1"))
                    .unwrap()
                    .evaluate("check", None)
                    .unwrap()
            };
            assert_eq!(evaluate(word), evaluate(symbol), "{n} {word} -1");
        }
    }
}

#[test]
fn arithmetic_binds_inside_comparisons_and_boolean_words_bind_outside() {
    run_native(r#"
        fn inside(n: Int) -> Bool {
            return n + 1 is at least 2 * 3 and not n is above 10
        }
        test "precedence" {
            assert not inside(4) and inside(5) and inside(10) and not inside(11)
            assert 2 is above 1 or 1 / 0 is below 3 and false
            assert 2 is at // whitespace and comments can separate words
                most 3
            assert (3 is above 1) is not false
        }
    "#);
}

#[test]
fn equality_preserves_context_for_typed_values() {
    run_native(r#"
        enum Outcome { Hold, Accept }
        test "typed equality" {
            let xs: List<Int> = []
            let item: Option<Int> = Some(7)
            let status: Result<Int, Text> = Err("missing")
            assert xs is []
            assert item is not None
            assert status is Err("missing")
            assert Outcome.Hold is not Outcome.Accept
            assert "is above" is "is above"
        }
    "#);
}

#[test]
fn comparison_words_still_work_as_names() {
    run_native(r#"
        type Range { is: Int, least: Int, most: Int }
        fn is(above: Int, below: Int) -> Bool {
            let at = above
            return above is at and below == above
        }
        test "contextual words" {
            let row = new Range { is: 3, least: 3, most: 4 }
            assert is(row.is, row.least)
            assert row.is is below row.most
        }
    "#);
}

#[test]
fn rejects_chains_with_mixed_spellings_and_mismatched_types() {
    for expr in [
        "1 is below 2 is below 3",
        "1 is at least 0 == true",
        "1 < 2 is not false",
        "true is true is true",
    ] {
        let err = expression(expr).err().expect("accepted chained comparison");
        assert_eq!(err.code, "ST101", "{expr}");
        assert_eq!(err.message, "comparisons cannot be chained", "{expr}");
    }
    for expr in ["1 is true", "true is above false", r#""a" is at most "z""#] {
        let err = expression(expr).err().expect("accepted incompatible types");
        assert_eq!(err.code, "ST120", "{expr}");
    }
    for expr in ["1 is", "1 is not", "1 is at least", "1 is at most", "1 is at 2"] {
        assert!(expression(expr).is_err(), "accepted {expr}");
    }
}

//! Exercise built-ins through the public compiler and evaluator.
use stane::program::{compile, EvalError, Program};

fn module(body: &str) -> Program {
    let source = format!("stane \"next\"\n{body}");
    compile(source.as_bytes()).unwrap_or_else(|d| panic!("{d:?}\n{source}"))
}

fn check_native(body: &str) {
    let results = module(body).run_tests();
    assert_eq!(results.len(), 1);
    assert!(results[0].failure.is_none(), "{results:?}");
}

#[test]
fn text_operations_count_bytes_and_preserve_case_and_internal_spaces() {
    check_native(r#"
        test "text" {
            assert bytes("Aé水") == 6
            assert !nonempty(" \t\r\n")
            assert nonempty(" \t0\n")
            assert trim(" \t\r\n two  words \n") == "two  words"
            assert join("a", "b") == "ab"
            assert contains("Aé水", "é")
            assert !contains("Stane", "stane")
            assert starts_with("Stane", "Sta")
            assert !starts_with("Stane", "tane")
            assert contains("", "") && starts_with("x", "")
        }
    "#);
    let p = module("fn keep(s: Text) -> Bool { return nonempty(s) && trim(s) == s }");
    let nbsp = "\"\u{a0}\"";
    assert_eq!(p.evaluate("keep", Some(nbsp.as_bytes())).unwrap(), "true");
}

#[test]
fn safe_indexing_preserves_the_element_type_and_never_wraps() {
    check_native(r#"
        type Row { title: Text }
        fn title_at(rows: List<Row>, index: Int) -> Text {
            match at(rows, index) {
                Some(row) => { return row.title }
                None => { return "missing" }
            }
        }
        test "zero-based access" {
            let rows = [new Row { title: "one" }, new Row { title: "two" }]
            let empty: List<Row> = []
            assert len(empty) == 0 && len(rows) == 2
            assert title_at(rows, 0) == "one"
            assert title_at(rows, len(rows) - 1) == "two"
            assert title_at(rows, -1) == "missing"
            assert title_at(rows, 2) == "missing"
            assert title_at(rows, 9223372036854775807) == "missing"
            assert title_at(empty, 0) == "missing"
        }
    "#);
}

#[test]
fn parsing_distinguishes_zero_from_malformed_or_out_of_range_input() {
    let p = module(r#"
        fn decimal(s: Text) -> Int {
            match parse_int(s) {
                Some(n) => { return n }
                None => { return 77 }
            }
        }
    "#);
    for (text, want) in [
        ("0", 0), ("-0", 0), ("-42", -42),
        ("9223372036854775807", i64::MAX), ("-9223372036854775808", i64::MIN),
    ] {
        let literal = format!("\"{text}\"");
        assert_eq!(p.evaluate("decimal", Some(literal.as_bytes())).unwrap(), want.to_string());
    }
    for text in [
        "", "-", "+1", "00", "-01", " 1", "1 ", "--1", "7.0", "1e2", "1_000",
        "３", "9223372036854775808", "-9223372036854775809",
    ] {
        let literal = format!("\"{text}\"");
        assert_eq!(p.evaluate("decimal", Some(literal.as_bytes())).unwrap(), "77", "{text:?}");
    }
}

#[test]
fn arithmetic_and_join_fail_at_the_call_site_when_the_result_will_not_fit() {
    let p = module(r#"
        fn magnitude(n: Int) -> Int { return abs(n) }
        fn size(s: Text) -> Int { return bytes(join(s, "é")) }
        test "extremes" {
            assert min(3, -8) == -8 && max(3, -8) == 3
            assert abs(-9223372036854775807) == 9223372036854775807
            assert abs(0) == 0
        }
    "#);
    assert!(p.run_tests()[0].failure.is_none());
    let exact = format!("\"{}\"", "x".repeat(1022));
    assert_eq!(p.evaluate("size", Some(exact.as_bytes())).unwrap(), "1024");
    let over = format!("\"{}\"", "x".repeat(1023));
    for (entry, value, code) in [
        ("size", over.as_str(), "ST130"),
        ("magnitude", "-9223372036854775808", "ST202"),
    ] {
        let Err(EvalError::Program(d)) = p.evaluate(entry, Some(value.as_bytes())) else {
            panic!("expected {code} from {entry}");
        };
        assert_eq!(d.code, code);
        assert!(d.end > d.start);
    }
}

#[test]
fn arity_and_types_are_checked_before_execution() {
    for expr in [
        "bytes()", "nonempty(1)", r#"contains("abc")"#, r#"starts_with(1, "x")"#,
        "trim(false)", r#"join("a", "b", "c")"#, r#"len("a")"#, "at([1], true)",
        "at(1, 0)", "min(1)", "max(false, 7)", "abs(1, 2)", "parse_int(3)",
        "at([1], 0) + 1", r#"parse_int("42") == 42"#,
    ] {
        let source = format!("stane \"next\"\nfn bad() -> Bool {{ let x = {expr} return true }}");
        assert!(compile(source.as_bytes()).is_err(), "accepted {expr}");
    }
}

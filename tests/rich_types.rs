//! M9 language boundaries. The host may supply data, never executable code.
use stane::program::{compile, EvalError, Program};

fn checked(body: &str) -> Program {
    compile(format!("stane \"next\"\n{body}").as_bytes())
        .unwrap_or_else(|d| panic!("{d:?}: {body}"))
}

fn refuses(body: &str) {
    let source = format!("stane \"next\"\n{body}");
    assert!(compile(source.as_bytes()).is_err(), "accepted: {body}");
}

#[test]
fn patterns_are_total_nominal_and_lexically_scoped() {
    let p = checked(r#"
        enum Reason { Missing, Above(Int) }
        type Item { value: Option<Int> }
        enum Decision { Allow, Stop(Reason) }
        workflow Decide(item: Item) -> Decision {
            match item.value {
                None => { return Decision.Stop(Reason.Missing) }
                Some(n) => {
                    if n > 3 { return Decision.Stop(Reason.Above(n)) }
                    return Decision.Allow
                }
            }
        }
        fn reduce(d: Decision) -> Int {
            var answer = 0
            match d {
                Decision.Allow => { set answer = 1 }
                Decision.Stop(reason) => {
                    match reason {
                        Reason.Missing => { set answer = -1 }
                        Reason.Above(n) => { set answer = n }
                    }
                }
            }
            let reason = 1
            return answer * reason
        }
        test "payload bindings disappear and outer updates survive" {
            assert reduce(Decide(new Item { value: Some(4) })) == 4
            assert reduce(Decide(new Item { value: None })) == -1
            assert reduce(Decide(new Item { value: Some(3) })) == 1
        }
    "#);
    assert!(p.run_tests()[0].failure.is_none());
    let out = p.evaluate("Decide", Some(b"new Item { value: Some(9) }")).unwrap();
    assert_eq!(out, "Decision.Stop(Reason.Above(9))");
    assert_eq!(p.evaluate("reduce", Some(out.as_bytes())).unwrap(), "9");
}

#[test]
fn reject_incomplete_arms_shadowing_wrong_types_and_ambiguous_cases() {
    for body in [
        "type Loop { next: Option<Loop> } fn x() -> Int { return 0 }",
        "enum R { Again(R) } fn x() -> Int { return 0 }",
        "enum R { X, X(Text) } fn x() -> Int { return 0 }",
        "enum R { X(Int) } fn x() -> R { return R.X }",
        "enum R { X } fn x() -> R { return R.X(0) }",
        "enum R { X(Bool) } fn x() -> R { return R.X(1) }",
        "enum R { X(Int) } fn x(r: R) -> Int { match r { R.X => { return 1 } } }",
        "fn bad() -> Int { let v = None return 1 }",
        "fn bad() -> Int { let v = Ok(1) return 1 }",
        "fn bad() -> Option<Int> { return Some(false) }",
        "fn bad() -> Result<Int, Bool> { return Err(0) }",
        "fn bad() -> Result<Int, Bool> { return Ok(false) }",
        "fn bad() -> Result<Int, Bool> { return None }",
        "fn bad() -> Option<Int> { return 1 }",
        "fn bad(o: Option<Int>) -> Int { return o + 1 }",
        "fn bad(o: Option<Int>) -> Int { match o { Some(n) => { return n } } }",
        "fn bad(o: Option<Int>) -> Int { match o { Some(o) => { return o } None => { return 0 } } }",
        "fn bad(o: Option<Int>) -> Int { match o { Some(n) => {} None => {} } return n }",
        "fn bad(o: Option<Int>) -> Int { match o { Some(n) => { set n = 4 } None => {} } return 0 }",
        "fn bad(o: Option<Int>) -> Int { match o { None(n) => {} Some(v) => {} } return 0 }",
        "fn bad(r: Result<Int, Text>) -> Int { match r { Ok(n) => { return n } } }",
        "fn bad(r: Result<Int, Text>) -> Int { match r { Err(e) => {} Err(d) => {} } return 0 }",
        "fn bad(r: Result<Int, Text>) -> Int { match r { Ok(n) => { return n } Err(e) => { return e } } }",
        "fn len(s: Text) -> Int { return 1 }",
    ] { refuses(body); }
}

#[test]
fn nested_values_have_one_canonical_literal_form_and_cannot_run_calls() {
    let p = checked(r#"
        enum Failure { Wait(Int), Unknown }
        type Row { code: Text, result: Result<Option<Bool>, Failure> }
        type Batch { rows: List<Row>, version: Int }
        fn echo(b: Batch) -> Batch { return b }
        fn choose() -> Bool { return true }
        test "known collection element type" {
            let xs: List<Option<Int>> = [None, Some(2)]
            assert xs == [None, Some(2)]
            assert xs != []
            let result: Result<Option<Int>, Failure> = Ok(None)
            assert result == Ok(None)
        }
    "#);
    assert!(p.run_tests()[0].failure.is_none());
    let data = r#"new Batch { version: 3, rows: [new Row { result: Ok(Some(true)), code: "X" }, new Row { code: "Y", result: Err(Failure.Wait(2)) }] }"#;
    let output = p.evaluate("echo", Some(data.as_bytes())).unwrap();
    assert_eq!(output, r#"new Batch { rows: [new Row { code: "X", result: Ok(Some(true)) }, new Row { code: "Y", result: Err(Failure.Wait(2)) }], version: 3 }"#);
    assert_eq!(p.evaluate("echo", Some(output.as_bytes())).unwrap(), output);
    for bad in [
        data.replace("true", "choose()"),
        data.replace("true", "!false"),
        data.replace("2)", "1 + 1)"),
        data.replace("2)", "abs(2))"),
        data.replace("Some(true)", "null"),
        data.replace("Some(true)", "None(true)"),
        data.replace("new Row", "new Batch"),
        data.replace("code:", "code: \"a\", code:"),
        data.replace("Failure.Wait(2)", "Failure.Unknown(2)"),
    ] {
        assert!(matches!(p.evaluate("echo", Some(bad.as_bytes())), Err(EvalError::Input(_))), "{bad}");
    }
}

#[test]
fn limit_expanded_schemas_before_host_export() {
    let ty = format!("{}Int{}", "Option<".repeat(11), ">".repeat(11));
    checked(&format!("fn f(x: {ty}) -> {ty} {{ return x }}"));
    refuses(&format!("fn f(x: Option<{ty}>) -> Int {{ return 0 }}"));
    let mut module = String::from("type A0 { value: Int }\n");
    for i in 1..=8 {
        let prev = i - 1;
        module.push_str(&format!("type A{i} {{ a: A{prev}, b: A{prev} }}\n"));
    }
    refuses(&(module + "fn f() -> Bool { return true }"));
}

#[test]
fn sharing_does_not_bypass_rendering_or_comparison_limits() {
    let repeat = vec!["x"; 24].join(", ");
    let rows = vec!["row"; 32].join(", ");
    let many = vec!["page"; 32].join(", ");
    let p = checked(&format!(r#"
        type Row {{ values: List<Text> }}
        type Page {{ rows: List<Row> }}
        fn build(x: Text) -> List<Page> {{
            let row = new Row {{ values: [{repeat}] }}
            let page = new Page {{ rows: [{rows}] }}
            return [{many}]
        }}
        fn compare(x: Text) -> Bool {{
            let pages = build(x)
            return pages == pages
        }}
    "#));
    for (entry, code) in [("build", "ST130"), ("compare", "ST200")] {
        assert!(matches!(
            p.evaluate(entry, Some(br#""abc""#)),
            Err(EvalError::Program(d)) if d.code == code
        ));
    }
}

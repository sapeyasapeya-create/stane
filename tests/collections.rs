use stane::program::{compile, Data, EvalError, Schema};
use std::collections::BTreeMap;

const GRID: &[u8] = include_bytes!("../examples/collections/grid.stane");

#[test]
fn generics_nest_in_lists_and_have_concrete_host_schemas() {
    let p = compile(GRID).unwrap();
    assert_eq!(p.test_count(), 3);
    for t in p.run_tests() { assert!(t.failure.is_none(), "{t:?}"); }
    let sample = include_bytes!("../examples/collections/input.txt");
    assert_eq!(p.evaluate("summarise", Some(sample)).unwrap(),
        "new Summary { count: 3, first: Ok(7) }");
    let (input, output) = p.signature("summarise").unwrap();
    assert_eq!(input, Schema::Record {
        name: "Batch<Int>".into(),
        fields: BTreeMap::from([("rows".into(), Schema::List(Box::new(Schema::List(Box::new(Schema::Int)))))])
    });
    assert!(matches!(output, Schema::Record { name, .. } if name == "Summary<Int, Issue>"));
    let input = |item| Data::Record(BTreeMap::from([
        ("rows".into(), Data::List(vec![Data::List(vec![]), Data::List(vec![item])])),
    ]));
    assert_eq!(p.evaluate_data("first_or_zero", input(Data::Int(6))).unwrap(), Data::Int(6));
    assert!(matches!(p.evaluate_data("first_or_zero", input(Data::Bool(true))), Err(EvalError::Input(_))));
    assert!(matches!(p.evaluate("summarise", Some(b"new Batch { rows: [[1], [false]] }")),
        Err(EvalError::Input(_))));
}

#[test]
fn nested_templates_substitute_through_containers_and_remain_nominal() {
    let p = compile(br#"stane "next"
        type Pair<A, B> { a: A, b: B }
        type Row<V> { entry: Pair<Text, Option<V>> }
        fn read(row: Row<Int>) -> Int { return recover(row.entry.b, 4) }
        test "construct" {
            let p = new Pair<Text, Option<Int>> { a: "k", b: Some(17) }
            assert read(new Row<Int> { entry: p }) == 17
        }"#).unwrap();
    assert!(p.run_tests()[0].failure.is_none());
    let input = br#"new Row { entry: new Pair { a: "k", b: None } }"#;
    assert_eq!(p.evaluate("read", Some(input)).unwrap(), "4");
}

#[test]
fn invalid_templates_and_malformed_recovery_are_compile_errors() {
    for body in [
        "type P<T, T> { x: T }",
        "type P<T> { x: U }",
        "type P<T> { x: P<T> }",
        "type P<A,B,C,D,E> { x: A }",
        "type P<T> { x: T } fn f(p: P) -> Int { return 1 }",
        "type P<T> { x: T } fn f(p: P<Int, Int>) -> Int { return 1 }",
        "type P<T> { x: T } fn f(p: P<Int>) -> P<Bool> { return p }",
        "type P<T> { x: T } fn f() -> P<Int> { return new P<Int> { x: false } }",
        "fn f() -> Int { return recover(1, 0) }",
        "fn f(x: Result<Int, Text>) -> Int { return recover(x, false) }",
        "fn f() -> List<List<Int>> { return [[1], [true]] }",
    ] {
        let src = format!("stane \"next\" {body} fn end() -> Int {{ return 0 }}");
        assert!(compile(src.as_bytes()).is_err(), "{body}");
    }
}

#[test]
fn recovery_propagates_computation_errors_and_is_lazy() {
    let p = compile(br#"stane "next"
        fn attempt(n: Int) -> Result<Int, Text> {
            if n < 0 { return Err("negative") }
            return Ok(10 / n)
        }
        fn main(n: Int) -> Int { return recover(attempt(n), 4) }
        fn alt(n: Int) -> Int { return recover(attempt(n), 10 / 0) }
        fn opt(n: Text) -> Int { return recover(parse_int(n), 0) }"#).unwrap();
    for (name, n, expected) in [("main", "-1", "4"), ("alt", "2", "5"), ("opt", "\"abc\"", "0")] {
        assert_eq!(p.evaluate(name, Some(n.as_bytes())).unwrap(), expected);
    }
    for (name, n) in [("main", "0"), ("alt", "-1")] {
        assert!(matches!(p.evaluate(name, Some(n.as_bytes())),
            Err(EvalError::Program(d)) if d.code == "ST202"));
    }
}

#[test]
fn repeated_fields_cannot_expand_a_template_past_the_shape_limit() {
    let nested = format!("{}Int{}", "Pair<".repeat(9), ">".repeat(9));
    let code = format!("stane \"next\" type Pair<T> {{ a: T, b: T }} fn f(x: {nested}) -> Bool {{ return true }}");
    assert_eq!(compile(code.as_bytes()).unwrap_err().code, "ST130");
}

//! The host interface and literal CLI interface use the same pure evaluator.
use stane::program::{compile, Data, EvalError, Schema};
use std::collections::BTreeMap;

fn record<const N: usize>(items: [(&str, Data); N]) -> Data {
    Data::Record(items.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

#[test]
fn signature_exposes_nominal_schemas_and_single_input_pure_entries_only() {
    let p = compile(br#"stane "next"
        enum Vote { Yes, No }
        type Ballot { vote: Vote, count: Int }
        fn votes(rows: List<Ballot>) -> Vote { return Vote.Yes }
        fn zero() -> Int { return 0 }
        fn two(x: Int, y: Int) -> Int { return x + y }
    "#).unwrap();
    let vote = Schema::Enum { name: "Vote".into(), variants: vec!["No".into(), "Yes".into()] };
    let ballot = Schema::Record {
        name: "Ballot".into(),
        fields: BTreeMap::from([
            ("vote".into(), vote.clone()),
            ("count".into(), Schema::Int),
        ]),
    };
    assert_eq!(p.signature("votes"), Some((Schema::List(Box::new(ballot)), vote)));
    for name in ["zero", "two", "missing"] {
        assert!(p.signature(name).is_none());
        assert!(matches!(p.evaluate_data(name, Data::Int(0)), Err(EvalError::Program(_))));
    }

    let p = compile(include_bytes!("fixtures/programs/build/module.stane")).unwrap();
    for name in ["Engineer", "Gatekeeper", "Queue", "Stage"] {
        assert!(p.signature(name).is_none());
        assert!(matches!(p.evaluate_data(name, record([])), Err(EvalError::Program(_))));
    }
}

#[test]
fn typed_decisions_match_literal_decisions_and_take_no_authority_from_input() {
    let p = compile(include_bytes!("fixtures/programs/copilot/validate.stane")).unwrap();
    for (amount, approved, expected) in [
        (18450, true, "Accept"),
        (18450, false, "Hold"),
        (18451, true, "Reject"),
    ] {
        let proposal = record([
            ("proposedPence", Data::Int(amount)),
            ("recordedPence", Data::Int(18450)),
            ("approved", Data::Bool(approved)),
            ("matched", Data::Bool(false)),
            ("duplicate", Data::Bool(false)),
        ]);
        let result = p.evaluate_data("Validate", proposal).unwrap();
        assert_eq!(result, Data::Variant(expected.into()));
        let literal = format!(
            "new Proposal {{ proposedPence: {amount}, recordedPence: 18450, \
             approved: {approved}, matched: false, duplicate: false }}"
        );
        assert_eq!(p.evaluate("Validate", Some(literal.as_bytes())).unwrap(),
                   format!("Decision.{expected}"));
    }
}

#[test]
fn records_and_enum_labels_require_an_exact_match() {
    let p = compile(br#"stane "next"
        enum Vote { Yes, No }
        type Ballot { vote: Vote }
        fn echo(rows: List<Ballot>) -> List<Ballot> { return rows }
    "#).unwrap();
    let yes = Data::Variant("Yes".into());
    let row = record([("vote", yes.clone())]);
    for rows in [Data::List(vec![]), Data::List(vec![row.clone()])] {
        assert_eq!(p.evaluate_data("echo", rows.clone()).unwrap(), rows);
    }
    for bad in [
        record([]),
        record([("Vote", yes.clone())]),
        record([("vote", yes.clone()), ("admin", Data::Bool(true))]),
        record([("vote", Data::Text("Yes".into()))]),
        record([("vote", Data::Variant("Vote.Yes".into()))]),
        record([("vote", Data::Variant("Maybe".into()))]),
        Data::List(vec![row.clone()]),
        Data::Int(1),
    ] {
        let result = p.evaluate_data("echo", Data::List(vec![row.clone(), bad]));
        assert!(matches!(result, Err(EvalError::Input(_))));
    }
}

#[test]
fn text_is_always_data_and_must_fit_the_stane_text_domain() {
    let p = compile(br#"stane "next" fn echo(s: Text) -> Text { return s }"#).unwrap();
    for text in [
        "\" } return true // \n\t\r\\".to_owned(),
        "\u{e9}".repeat(512),
    ] {
        let value = Data::Text(text);
        assert_eq!(p.evaluate_data("echo", value.clone()).unwrap(), value);
    }
    for text in ["a\0b".to_owned(), "\u{000b}".into(), "\x7f".into(), "\u{e9}".repeat(513)] {
        assert!(matches!(p.evaluate_data("echo", Data::Text(text)), Err(EvalError::Input(_))));
    }
    assert!(matches!(p.evaluate_data("echo", Data::Variant("Yes".into())), Err(EvalError::Input(_))));
}

#[test]
fn aggregate_limits_apply_to_both_input_and_materialised_output() {
    let p = compile(br#"stane "next"
        fn echo(xs: List<Text>) -> List<Text> { return xs }
        fn ignore(xs: List<Int>) -> Bool { return true }
    "#).unwrap();
    let at_limit = Data::List(vec![Data::Text("x".repeat(256)); 255]); // 1 + 255 * 257
    assert_eq!(p.evaluate_data("echo", at_limit.clone()).unwrap(), at_limit);
    let too_large = Data::List(vec![Data::Text("x".repeat(257)); 255]);
    assert!(matches!(p.evaluate_data("echo", too_large), Err(EvalError::Input(_))));
    let too_many = Data::List(vec![Data::Int(1); 65_536]);
    assert!(matches!(p.evaluate_data("ignore", too_many), Err(EvalError::Input(_))));

    let copies = vec!["pair"; 32].join(",");
    let module = format!(r#"stane "next"
        type Pair {{ a: Text, b: Text }}
        fn repeat(s: Text) -> List<Pair> {{
            let pair = new Pair {{ a: s, b: s }}
            return [{copies}]
        }}
    "#);
    let p = compile(module.as_bytes()).unwrap();
    let result = p.evaluate_data("repeat", Data::Text("x".repeat(1024)));
    assert!(matches!(result, Err(EvalError::Program(d)) if d.code == "ST130"));
}

#[test]
fn checked_arithmetic_and_loop_failures_remain_program_errors() {
    let p = compile(br#"stane "next"
        fn sum(xs: List<Int>) -> Int {
            var total = 0
            for x in xs limit 2 { set total = total + x }
            return total
        }
    "#).unwrap();
    for (items, code) in [(vec![i64::MAX, 1], "ST202"), (vec![1, 2, 3], "ST203")] {
        let result = p.evaluate_data("sum", Data::List(items.into_iter().map(Data::Int).collect()));
        assert!(matches!(result, Err(EvalError::Program(d)) if d.code == code));
    }
    let valid = Data::List(vec![Data::Int(750), Data::Int(150)]);
    assert_eq!(p.evaluate_data("sum", valid).unwrap(), Data::Int(900));
}

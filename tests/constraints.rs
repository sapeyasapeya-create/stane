//! Native integer constraints share ordinary Stane expression semantics.
use stane::program::{compile, Data, EvalError, Program};

fn predicate(clauses: &str, expr: &str) -> Result<Program, stane::Diagnostic> {
    compile(format!(
        "stane \"next\"\nconstraint Limit {{ {clauses} }}\nfn fits(n: Int) -> Bool {{ return {expr} }}"
    ).as_bytes())
}

#[test]
fn inclusive_signed_ranges_match_rust_at_the_edges() {
    for (clauses, low, high) in [
        ("minimum -9223372036854775808 maximum 9223372036854775807", i64::MIN, i64::MAX),
        ("maximum -2 minimum -8", -8, -2),
        ("minimum 0 maximum 0", 0, 0),
        ("minimum 1", 1, i64::MAX),
        ("maximum 42", i64::MIN, 42),
    ] {
        let p = predicate(clauses, "n satisfies Limit").unwrap();
        for n in [i64::MIN, low.saturating_sub(1), low, -1, 0, 1, high, high.saturating_add(1), i64::MAX] {
            let expected = (low..=high).contains(&n);
            assert_eq!(p.evaluate_data("fits", Data::Int(n)).unwrap(), Data::Bool(expected));
            assert_eq!(p.evaluate("fits", Some(n.to_string().as_bytes())).unwrap(), expected.to_string());
        }
        assert!(matches!(p.evaluate_data("fits", Data::Bool(true)), Err(EvalError::Input(_))));
    }
}

#[test]
fn malformed_ranges_and_duplicate_clauses_never_compile() {
    for clauses in [
        "", "minimum 1 maximum 0", "maximum -1 minimum 0", "minimum 1 minimum 1",
        "maximum 20 maximum 30", "must equal amount must equal amount",
        "minimum 0 maximum 4 minimum 1", "minimum 1 + 2", "min 3", "maximum true",
        "minimum \"2\"", "must equal", "minimum -9223372036854775809",
        "maximum 9223372036854775808", "minimum proposed",
    ] {
        // The function deliberately does not use the declaration. Its
        // well-formedness must be checked independently of any use site.
        assert!(predicate(clauses, "true").is_err(), "accepted {clauses}");
    }
}

#[test]
fn typed_predicates_do_not_chain_or_coerce() {
    for expr in [
        "true satisfies Limit", "\"5\" satisfies Limit", "[5] satisfies Limit",
        "n satisfies Missing", "n satisfies Limit is true", "n is 5 satisfies Limit",
        "n satisfies Limit satisfies Limit", "n satisfies Limit + 1",
    ] {
        assert!(predicate("minimum 1", expr).is_err(), "accepted {expr}");
    }
}

#[test]
fn pure_native_tests_share_precedence_short_circuiting_and_faults() {
    let source = br#"stane "next"
constraint Small { minimum 2 maximum 4 }
fn nextFits(n: Int) -> Bool { return n + 1 satisfies Small }
test "arithmetic binds first" {
    assert 1 + 2 * 1 satisfies Small and not 7 satisfies Small
    assert (4 satisfies Small) is true
    assert 8 satisfies Small or nextFits(1)
}
test "skip the faulty branch" {
    assert 2 satisfies Small or 1 / 0 satisfies Small
    assert not (1 satisfies Small and 1 / 0 satisfies Small)
}"#;
    let stane::Source::Program(p) = stane::check_source(source).unwrap() else { panic!() };
    assert_eq!(p.test_count(), 2);
    assert!(p.run_tests().iter().all(|t| t.failure.is_none()));
    assert!(matches!(p.evaluate_data("nextFits", Data::Int(i64::MAX)),
        Err(EvalError::Program(d)) if d.code == "ST202"));
    let trace = p.trace_html("nextFits", Some(b"87654321")).unwrap();
    assert!(trace.contains("Constraint") && trace.contains("Fail"));
    assert!(!trace.contains("87654321"));
}

const MATCH: &str = r#"stane "next"
constraint Amount { maximum 50 must equal recorded minimum 1 }
type Args { proposed: Int, recorded: Int }
type Facts { recorded: Int }
enum Reason { Mismatch }
guard Review(request: Args) {
    facts ledger: Facts from Register
    require proposed satisfies Amount else Reject(Mismatch)
    permit Queue on localQueue once expires 60s
    audit DecisionRecord
}"#;

#[test]
fn must_equal_uses_the_fact_even_when_the_request_duplicates_its_name() {
    let p = compile(MATCH.as_bytes()).unwrap();
    for (proposed, claimed, fact, grant) in [
        (1, 88, 1, true), (50, 20, 50, true), (10, 10, 11, false),
        (0, 0, 0, false), (51, 51, 51, false),
    ] {
        let proposal = format!(
            "new Proposal {{ args: new Args {{ proposed: {proposed}, recorded: {claimed} }},
                facts: new Facts {{ recorded: {fact} }}, approved: true }}"
        );
        let decision = p.evaluate("Review", Some(proposal.as_bytes())).unwrap();
        assert_eq!(decision, if grant { "Decision.Apply(Operation.Queue)" }
                              else { "Decision.Reject(Reason.Mismatch)" });
    }
}

#[test]
fn locals_and_non_integer_fields_cannot_stand_in_for_trusted_facts() {
    for ty in ["other: Int", "recorded: Bool", "recorded: Text"] {
        let bad = MATCH.replace("Facts { recorded: Int }", &format!("Facts {{ {ty} }}"));
        assert_eq!(compile(bad.as_bytes()).unwrap_err().code, "ST211");
    }
    let bad = predicate("must equal n", "n satisfies Limit").unwrap_err();
    assert_eq!(bad.code, "ST211");
    let test = br#"stane "next" constraint Limit { must equal count }
        test "forged" { let count = 1 assert 1 satisfies Limit }"#;
    assert_eq!(compile(test).unwrap_err().code, "ST211");
}

#[test]
fn a_constraint_cannot_read_the_private_slot_or_replace_its_single_check() {
    let screen = include_str!("../examples/guards/screen.stane");
    for (rule, condition) in [
        ("minimum 1", "reading satisfies Threshold"),
        ("minimum 1", "evidence.reading satisfies Threshold"),
        ("must equal reading", "1 satisfies Threshold"),
    ] {
        let bad = screen.replace("guard Screen", &format!("constraint Threshold {{ {rule} }} guard Screen"))
            .replace("active and requested", condition);
        assert!(compile(bad.as_bytes()).is_err(), "accepted {condition}");
    }
    let bad = screen.replace("guard Screen", "constraint Threshold { minimum 1 } guard Screen")
        .replace("within 100000000 to 200000000", "satisfies Threshold");
    assert!(compile(bad.as_bytes()).is_err());
}

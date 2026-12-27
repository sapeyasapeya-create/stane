//! Guard metadata, authority and the public projection of a sensitive record.
use stane::program::{compile, EvalError, Program, Schema};

const CLOSE: &str = include_str!("../examples/guards/close.stane");
const INVOICE: &str = include_str!("../examples/guards/invoice.stane");
const SCREEN: &str = include_str!("../examples/guards/screen.stane");
const RANGE: &str = "within 100000000 to 200000000";

fn checked(source: &str) -> Program {
    let program = compile(source.as_bytes()).unwrap();
    let tests = program.run_tests();
    assert!(!tests.is_empty() && tests.iter().all(|t| t.failure.is_none()), "{tests:?}");
    program
}

fn reject(source: &str, old: &str, replacement: &str, code: &str) {
    assert!(source.contains(old), "missing fixture fragment {old}");
    let bad = source.replacen(old, replacement, 1);
    let error = compile(bad.as_bytes()).expect_err("accepted an invalid guard");
    assert_eq!(error.code, code, "{old} -> {replacement} produced {error:?}");
}

#[test]
fn guard_binds_a_single_typed_operation_and_keeps_legacy_plans_working() {
    let p = checked(CLOSE);
    let g = p.guard().unwrap();
    assert_eq!(g.register, "CaseRegister");
    assert_eq!(g.destination, "localQueue");
    assert_eq!(g.operation, "CloseCase");
    assert_eq!(g.seconds, 60);
    assert!(g.screening.is_none());
    let old = checked(include_str!("fixtures/programs/guards/close.stane"));
    assert!(old.guard().is_none());
    assert_eq!(p.signature("CloseCase").unwrap(), old.signature("plan").unwrap());
    for (old, new, code) in [
        ("Reject(AlreadyClosed)", "Reject(Unknown)", "ST170"),
        ("Hold(UnfinishedWork)", "Apply(CloseCase)", "ST170"),
        ("expires 60s", "expires 301s", "ST170"),
        ("audit DecisionRecord", "", "ST101"),
        ("guard CloseCase", "enum Operation { Open } guard CloseCase", "ST170"),
    ] {
        reject(CLOSE, old, new, code);
    }
}

#[test]
fn field_shorthand_never_guesses_between_request_and_evidence() {
    let shared = CLOSE.replace("reviewedResolution", "resolution");
    let explicit = shared.replace("nonempty(resolution) and resolution is resolution",
                                  "nonempty(request.resolution) && request.resolution == evidence.resolution");
    checked(&explicit);
    reject(&explicit, "request.resolution", "resolution", "ST110");
}

#[test]
fn two_live_readers_must_both_release_before_one_exclusive_write() {
    checked(INVOICE);
    for (old, new, code) in [
        ("release accounts", "", "ST181"),
        ("release review", "", "ST181"),
        ("release review", "release review release review", "ST181"),
        ("as review", "as accounts", "ST181"),
        ("review.matched", "accounts.matched", "ST110"),
        ("review.matched", "approval.matched", "ST110"),
        ("validate(request)", "validate(ledger)", "ST101"),
        ("acquire approval", "acquire another", "ST181"),
        ("as writer", "as review", "ST181"),
        ("using writer", "using approval", "ST182"),
        ("audit DecisionRecord", "perform QueueReview on localQueue using writer once expires 60s", "ST182"),
    ] {
        reject(INVOICE, old, new, code);
    }
}

#[test]
fn fixed_predicates_carry_their_bounds_and_purpose() {
    for (predicate, bounds) in [
        (RANGE, (100_000_000, 200_000_000)),
        ("within -9 to -2", (-9, -2)),
        ("is at least 0", (0, i64::MAX)),
        ("is at most -1", (i64::MIN, -1)),
    ] {
        let p = checked(&SCREEN.replace(RANGE, predicate));
        let rule = p.guard().unwrap().screening.as_ref().unwrap();
        assert_eq!((rule.low, rule.high), bounds);
        assert_eq!(rule.field, "reading");
        assert_eq!(rule.purpose, "Check the instrument before queuing a review");
    }
}

#[test]
fn neither_record_exposes_a_marked_field_to_a_stane_program_or_host() {
    let marked_args = SCREEN.replace(", sensitive reading: Int", "")
        .replace("requested: Bool", "requested: Bool, sensitive reading: Int");
    for (src, owner) in [(SCREEN, "Facts"), (marked_args.as_str(), "Args")] {
        let p = checked(src);
        assert_eq!(p.guard().unwrap().screening.as_ref().unwrap().record, owner);
        let (Schema::Record { fields, .. }, _) = p.signature("Screen").unwrap() else { panic!() };
        assert_eq!(fields.len(), 4);
        assert_eq!(fields["passed"], Schema::Bool);
        for key in ["args", "facts"] {
            let Schema::Record { fields, .. } = &fields[key] else { panic!() };
            assert_eq!(fields.len(), 1);
            assert!(!fields.contains_key("reading"));
        }
        for expr in ["reading is 1", "request.reading is 1", "evidence.reading is 1", "passed"] {
            reject(src, "active and requested", expr, "ST110");
        }
        let input = b"new Proposal { args: new Args { requested: true },
            facts: new Facts { active: true, reading: 91357 }, approved: true, passed: true }";
        assert!(matches!(p.evaluate("Screen", Some(input)), Err(EvalError::Input(_))));
    }
}

#[test]
fn sensitive_input_requires_one_explicit_nontrivial_check_and_a_purpose() {
    let ordinary = br#"stane "next" type Facts { active: Bool, sensitive reading: Int }
        fn ready(f: Facts) -> Bool { return f.active }"#;
    let labelled = compile(ordinary).unwrap();
    assert_eq!(labelled.sensitive_fields().collect::<Vec<_>>(), [("Facts", "reading")]);
    assert!(labelled.guard().is_none());
    for (old, new, code) in [
        ("sensitive reading: Int", "reading: Bool", "ST190"),
        ("sensitive reading: Int", "sensitive reading: Text", "ST190"),
        ("active: Bool", "sensitive second: Int", "ST190"),
        ("requested: Bool", "requested: Bool, raw: Int", "ST190"),
        ("check reading", "check another", "ST191"),
        ("check reading", "permit", "ST191"),
        (RANGE, "within 2 to 1", "ST191"),
        (RANGE, "within -9223372036854775808 to 9223372036854775807", "ST191"),
        (RANGE, "is requested", "ST191"),
        (RANGE, "is 5", "ST191"),
        (RANGE, "within 5 to 5", "ST191"),
        (RANGE, "is at least -9223372036854775807", "ST191"),
        (RANGE, "is at most -9223372036854775808", "ST191"),
        (RANGE, "is true", "ST191"),
        ("200000000 once", "200000000", "ST101"),
        ("Check the instrument before queuing a review", "  ", "ST191"),
        ("permit QueueReview", "check reading is 1 once", "ST101"),
    ] {
        reject(SCREEN, old, new, code);
    }
}

#[test]
fn downstream_contracts_expose_labels_without_values_or_policy_bounds() {
    for (file, record, field, handling) in [
        ("label", "Form", "contact", "label"),
        ("screen", "Facts", "reading", "single-check"),
    ] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_stane"))
            .args(["inspect", "--sensitive", &format!("examples/guards/{file}.stane")])
            .output().unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), format!(
            r#"[{{"record":"{record}","field":"{field}","sensitive":true,"handling":"{handling}"}}]"#
        ));
    }
    println!("M19.5 PASS: readable rules expose only the field contract");
}

#[test]
fn guard_supports_an_entirely_transient_facts_record() {
    let empty = SCREEN.replace("active: Bool, ", "")
        .replace("active and requested", "requested").replace("active: true", "");
    checked(&empty);
}

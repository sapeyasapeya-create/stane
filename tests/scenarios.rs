use stane::program::{compile, Program, ScenarioResult};

const GUARD: &str = r#"stane "next"
type Args { units: Int, note: Text }
type Facts { available: Int }
enum Reason { TooMany, MissingApproval }
guard Supply(order: Args) {
    facts stock: Facts from Warehouse
    require units is at most available else Reject(TooMany)
    hold if not approved { reason MissingApproval }
    permit Reserve on localQueue once expires 60s
    audit DecisionRecord
}
"#;

const CASE: &str = r#"scenario "boundary" {
    request new Args { units: 8, note: "fixture-sentinel" }
    facts new Facts { available: 8 }
    approved true
    expect Apply(Reserve)
}"#;

fn suite(cases: &str) -> Program {
    compile(format!("{GUARD}{cases}").as_bytes()).unwrap()
}

#[test]
fn structured_results_report_decisions_without_fixture_data_or_ordinary_tests() {
    let excess = CASE.replace("boundary", "excess").replace("units: 8", "units: 9")
        .replace("Apply(Reserve)", "Reject(MissingApproval)");
    let hold = CASE.replace("boundary", "scenario: review").replace("approved true", "approved false")
        .replace("Apply(Reserve)", "Hold(MissingApproval)");
    let ordinary = r#"test "scenario: placeholder" { assert false }"#;
    let source = GUARD.replace("require units", r#"require note == "fixture-sentinel" and units"#);
    let p = compile(format!("{source}{CASE}\n{ordinary}\n{excess}\n{hold}").as_bytes()).unwrap();
    let observed: Vec<ScenarioResult> = p.scenario_results();
    assert_eq!(observed, p.scenario_results());
    let native = p.run_scenarios();
    assert_eq!(observed.len(), 3);
    assert_eq!(observed.len(), native.len());
    for (row, test) in observed.iter().zip(native) {
        assert_eq!(format!("scenario: {}", row.name), test.name);
        assert_eq!(row.failure, test.failure);
    }
    assert_eq!(observed[0].name, "boundary");
    assert_eq!(observed[0].expected, "Apply(Reserve)");
    assert_eq!(observed[0].actual.as_deref(), Some("Apply(Reserve)"));
    assert!(observed[0].failure.is_none());
    assert_eq!(observed[1].name, "excess");
    assert_eq!(observed[1].expected, "Reject(MissingApproval)");
    assert_eq!(observed[1].actual.as_deref(), Some("Reject(TooMany)"));
    assert_eq!(observed[1].failure.as_ref().unwrap().code, "ST201");
    assert_eq!(observed[2].name, "scenario: review");
    assert_eq!(observed[2].actual.as_deref(), Some("Hold(MissingApproval)"));
    assert!(observed[2].failure.is_none());
    let display = format!("{observed:?}");
    for private in ["fixture-sentinel", "available", "units", "placeholder"] {
        assert!(!display.contains(private));
    }
    assert!(suite(ordinary).scenario_results().is_empty());
}

#[test]
fn typed_scenarios_repeat_without_spending_authority() {
    let hold = CASE.replace("boundary", "review").replace("approved true", "approved false")
        .replace("Apply(Reserve)", "Hold(MissingApproval)");
    let reject = CASE.replace("boundary", "excess").replace("units: 8", "units: 9")
        .replace("Apply(Reserve)", "Reject(TooMany)");
    let p = suite(&format!("{CASE}\n{hold}\n{reject}"));
    assert_eq!(p.test_count(), 3);
    for _ in 0..2 {
        let results = p.run_tests();
        assert_eq!(results[0].name, "scenario: boundary");
        assert!(results.iter().all(|t| t.failure.is_none()), "{results:?}");
    }
}

#[test]
fn mismatch_points_at_expect_without_echoing_data_and_later_tests_still_run() {
    let wrong = CASE.replace("Apply(Reserve)", "Reject(TooMany)");
    let p = suite(&format!("{wrong}\ntest \"after\" {{ assert true }}"));
    let results = p.run_tests();
    let d = results[0].failure.as_ref().unwrap();
    assert_eq!(d.code, "ST201");
    assert_eq!(d.start, GUARD.len() + wrong.find("expect").unwrap());
    assert!(!format!("{results:?}").contains("fixture-sentinel"));
    assert!(results[1].failure.is_none());

    // Same tag but a different reason must also fail the assertion.
    let reason = CASE.replace("units: 8", "units: 9")
        .replace("Apply(Reserve)", "Reject(MissingApproval)");
    assert!(suite(&reason).run_tests()[0].failure.is_some());
}

#[test]
fn runtime_faults_are_not_decisions() {
    let guard = GUARD.replace("units is at most", "units / 0 is at most");
    let p = compile(format!("{guard}{CASE}").as_bytes()).unwrap();
    assert_eq!(p.run_tests()[0].failure.as_ref().unwrap().code, "ST202");
    let observed = p.scenario_results();
    assert_eq!(observed[0].expected, "Apply(Reserve)");
    assert!(observed[0].actual.is_none());
    assert_eq!(observed[0].failure, p.run_scenarios()[0].failure);
    assert!(!format!("{observed:?}").contains("fixture-sentinel"));
}

#[test]
fn fixtures_are_literal_complete_and_nominally_typed() {
    for (old, replacement) in [
        ("new Args", "new Facts"),
        ("units: 8", "units: 8, units: 8"),
        ("units: 8", "units: true"),
        ("units: 8", "units: 4 + 4"),
        ("units: 8", "units: read()"),
        ("available: 8", "available: 8, fixture_sentinel: true"),
        ("facts new Facts { available: 8 }", ""),
        ("approved true", "approved false passed true"),
        ("approved true", "approved 1"),
        ("approved true", ""),
        ("Apply(Reserve)", "Apply(TooMany)"),
        ("Apply(Reserve)", "Hold(Reserve)"),
        ("Apply(Reserve)", "Reject(Unknown)"),
        ("Apply(Reserve)", "Send(Reserve)"),
        ("Apply(Reserve)", "Apply(Reserve) expect Apply(Reserve)"),
    ] {
        let bad = CASE.replace(old, replacement);
        let err = compile(format!("{GUARD}{bad}").as_bytes()).unwrap_err();
        assert!(!err.message.contains("fixture_sentinel"));
        assert!(!err.message.contains("fixture-sentinel"));
    }
}

#[test]
fn scenarios_require_a_guard_and_a_distinct_bounded_title() {
    assert!(compile(format!("stane \"next\" fn f() -> Bool {{ return true }} {CASE}").as_bytes()).is_err());
    assert!(compile(format!("{GUARD}{CASE}\n{CASE}").as_bytes()).is_err());
    for title in ["", "  ", "two\\nlines", &"a".repeat(161)] {
        let bad = CASE.replace("boundary", title);
        assert!(compile(format!("{GUARD}{bad}").as_bytes()).is_err());
    }
    assert_eq!(suite(&CASE.replace("boundary", &"a".repeat(160))).test_count(), 1);
}

#[test]
fn sensitive_scenarios_require_only_a_simulated_result() {
    let guard = r#"stane "next"
type Args { requested: Bool }
type Facts { sensitive reading: Int }
enum Reason { Review }
guard Instrument(request: Args) {
    facts sample: Facts from Monitor
    check reading within 20 to 50 once for "Calibration" else Hold(Review)
    permit Inspect on localQueue once expires 60s
    audit DecisionRecord
}
"#;
    let fixture = r#"scenario "outside" {
    request new Args { requested: true }
    facts new Facts {}
    approved true
    passed false
    expect Hold(Review)
}"#;
    let p = compile(format!("{guard}{fixture}").as_bytes()).unwrap();
    assert!(p.run_tests()[0].failure.is_none());
    assert_eq!(p.scenario_results(), vec![ScenarioResult {
        name: "outside".into(),
        expected: "Hold(Review)".into(),
        actual: Some("Hold(Review)".into()),
        failure: None,
    }]);
    for bad in [
        fixture.replace("passed false", ""),
        fixture.replace("passed false", "passed 12345678"),
        fixture.replace("new Facts {}", "new Facts { reading: 12345678 }"),
    ] {
        let err = compile(format!("{guard}{bad}").as_bytes()).unwrap_err();
        assert!(!err.message.contains("12345678"));
    }
}

#[test]
fn two_failing_checks_keep_the_first_outcome_in_declared_order() {
    let capacity = "require units is at most available else Reject(TooMany)";
    let approval = "hold if not approved { reason MissingApproval }";
    let reversed = GUARD.replace(&format!("{capacity}\n    {approval}"), &format!("{approval}\n    {capacity}"));
    let both = CASE.replace("units: 8", "units: 9").replace("approved true", "approved false");
    for (rules, first) in [(GUARD, "Reject(TooMany)"), (reversed.as_str(), "Hold(MissingApproval)")] {
        let input = both.replace("Apply(Reserve)", first);
        let p = compile(format!("{rules}{input}").as_bytes()).unwrap();
        assert_eq!(p.scenario_results()[0].actual.as_deref(), Some(first));
        assert!(p.run_scenarios()[0].failure.is_none());
    }
}

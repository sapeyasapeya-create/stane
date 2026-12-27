//! M28. Compare static findings with the real decision engine, including
//! malformed expectations, imported rules and an unsaved entry buffer.
use stane::program::{compile, load, load_buffer, lock, Program};
use std::fs;
use std::path::{Path, PathBuf};

fn parse(source: &str) -> Program {
    compile(source.as_bytes()).unwrap_or_else(|d| panic!("{d:?}\n{source}"))
}

fn guard(rules: &str) -> Program {
    parse(&format!(r#"stane "next"
type Args {{ n: Int }}
type Facts {{ n: Int, active: Bool }}
enum Reason {{ Pending, Limit }}
constraint Small {{ minimum 1 maximum 10 }}
constraint Large {{ minimum 11 maximum 100 }}
constraint Match {{ minimum 1 maximum 10 must equal n }}
guard Decide(request: Args) {{
    facts ledger: Facts from Register
    {rules}
    permit Queue on localQueue once expires 60s
    audit DecisionRecord
}}"#))
}

#[test]
fn only_projected_facts_count_through_read_loans_and_helpers() {
    let source = r#"stane "next"
type Args { note: Text }
type Facts { used: Bool, ignored: Bool, extra: Bool }
enum Reason { Stop, Spare }
fn allowed(x: Facts) -> Bool { return x.used }
fn passThrough(x: Facts) -> Bool { let snapshot = x return allowed(snapshot) }
guard Review(request: Args) {
    facts evidence: Facts from Records
    let approval = validate(request)
    borrow approval as view
    require passThrough(view) and view.extra else Reject(Stop)
    release view
    acquire approval as writer
    perform Save on localQueue using writer once expires 60s
    audit DecisionRecord
}
scenario "private title" {
    request new Args { note: "private payload" }
    facts new Facts { used: false, ignored: true, extra: true }
    approved true
    expect Reject(Spare)
}"#;
    let p = parse(source);
    let issues = p.guard_diagnostics();
    assert_eq!(issues.iter().map(|w| w.code).collect::<Vec<_>>(), ["STW01", "STW02", "STW03", "STW03"]);
    assert_eq!(issues[0].location.path, Path::new("<memory>"));
    assert_eq!((issues[0].location.line, issues[0].location.column), (3, 26));
    assert!(issues[0].message.contains("Facts.ignored"));
    assert!(issues[1].message.contains("Reason.Spare"));
    assert!(issues[2].message.contains("Reject(Stop)"));
    assert!(issues[3].message.contains("Apply(Save)"));
    assert!(!format!("{issues:?}").contains("private"));
    let (coverage, results) = p.guard_coverage_with_results();
    assert!(coverage.iter().all(|c| c.expected == 0 && c.passed == 0));
    assert_eq!(results[0].actual.as_deref(), Some("Reject(Stop)"));
    assert_eq!(results[0].failure.as_ref().unwrap().code, "ST201");
}

#[test]
fn declared_expectations_are_distinct_from_observed_passing_outcomes() {
    let source = r#"stane "next"
type Args { count: Int }
type Facts { active: Bool }
enum Reason { Block }
guard Check(request: Args) {
    facts ledger: Facts from Register
    require active else Hold(Block)
    require count > 0 else Reject(Block)
    permit Send on queue once expires 60s
    audit DecisionRecord
}
test "scenario: ordinary" { assert false }
scenario "wrong tag" {
    request new Args { count: 0 }
    facts new Facts { active: true }
    approved true
    expect Hold(Block)
}
scenario "valid" {
    request new Args { count: 1 }
    facts new Facts { active: true }
    approved true
    expect Apply(Send)
}"#;
    let p = parse(source);
    let warnings = p.guard_diagnostics();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].message.contains("Reject(Block)"));
    assert!(p.guard_outcomes().iter().all(|r| r.passed == 0));
    let (coverage, results) = p.guard_coverage_with_results();
    assert_eq!(results.len(), 2);
    assert_eq!(coverage.iter().map(|c| (c.outcome.as_str(), c.expected, c.passed)).collect::<Vec<_>>(),
        [("Hold(Block)", 1, 0), ("Reject(Block)", 0, 0), ("Apply(Send)", 1, 1)]);
    assert_eq!(p.guard_diagnostics(), warnings);
    let bad = parse(&source.replace("count > 0", "count / 0 > 0"));
    assert_eq!(bad.guard_diagnostics(), warnings);
    let (coverage, results) = bad.guard_coverage_with_results();
    assert!(coverage.iter().all(|c| c.passed == 0));
    assert!(results.iter().all(|r| r.actual.is_none() && r.failure.as_ref().unwrap().code == "ST202"));
}

#[test]
fn screening_counts_without_disclosing_its_bounds_purpose_or_test_data() {
    let source = include_str!("../examples/guards/screen.stane");
    let p = parse(source);
    let warnings = p.guard_diagnostics();
    assert_eq!(warnings.len(), 4);
    assert!(warnings.iter().all(|w| w.code == "STW03"));
    assert!(warnings.iter().any(|w| w.message.contains("Hold(OutsideRange)")));
    let printed = format!("{warnings:?}{:?}", p.guard_coverage());
    for private in ["100000000", "200000000", "Check the instrument", "reading"] {
        assert!(!printed.contains(private));
    }
    let cases = format!("{source}\n{}", r#"scenario "private fixture" {
        request new Args { requested: true }
        facts new Facts { active: true }
        approved true
        passed false
        expect Hold(OutsideRange)
    }"#);
    let row = parse(&cases).guard_coverage().into_iter().find(|row| row.outcome == "Hold(OutsideRange)").unwrap();
    assert_eq!((row.expected, row.passed), (1, 1));
}

#[test]
fn an_earlier_hold_can_hide_a_rejection_without_changing_evaluation_order() {
    let p = guard("hold if not active { reason Pending }
    require ledger.active else Reject(Limit)");
    let input = b"new Proposal { args: new Args { n: 1 }, facts: new Facts { n: 2, active: false }, approved: true }";
    let outcome = p.evaluate("Decide", Some(input)).unwrap();
    assert_eq!(outcome, "Decision.Hold(Reason.Pending)");
    let w = p.guard_diagnostics().into_iter().find(|w| w.code == "STW04").unwrap();
    assert!(w.message.contains("Hold(Pending)") && w.message.contains("Reject(Limit)"));
    assert_eq!(w.location.line, w.related.unwrap().line + 1);
    assert_eq!(p.evaluate("Decide", Some(input)).unwrap(), outcome);
}

#[test]
fn disjoint_and_redundant_integer_checks_include_strict_edges_and_named_ranges() {
    for (early, late, code) in [
        ("request.n satisfies Small", "request.n satisfies Large", "STW05"),
        ("request.n satisfies Small", "request.n is at most 10", "STW04"),
        ("ledger.n is above 5", "6 > ledger.n", "STW05"),
        ("ledger.n is above 5", "ledger.n >= 6", "STW04"),
        ("ledger.n > -4 and ledger.n < 8", "ledger.n < 9", "STW04"),
        ("ledger.n > 5", "ledger.n < 5 and active", "STW05"),
        ("ledger.n > 100", "ledger.n > 9223372036854775807", "STW05"),
        ("ledger.n < 100", "ledger.n < -9223372036854775808", "STW05"),
    ] {
        let p = guard(&format!("require {early} else Hold(Pending)\n    require {late} else Reject(Limit)"));
        let w = p.guard_diagnostics().into_iter().find(|w| w.code == code)
            .unwrap_or_else(|| panic!("{early}, {late}"));
        assert!(w.related.is_some());
        assert!(!w.message.contains(|c: char| c.is_ascii_digit()));
    }
    for (early, late) in [
        ("request.n > 10", "ledger.n <= 10"),
        ("request.n satisfies Small", "request.n satisfies Match"),
        ("request.n > 10", "request.n > 5 and active"),
        ("request.n > 10 or active", "request.n <= 10"),
        ("ledger.n >= 10", "ledger.n <= 10"),
    ] {
        let p = guard(&format!("require {early} else Hold(Pending) require {late} else Reject(Limit)"));
        assert!(p.guard_diagnostics().iter().all(|w| !matches!(w.code, "STW04" | "STW05")), "{early}, {late}");
    }
}

#[test]
fn whole_record_comparison_reads_both_public_fields() {
    let p = guard("require ledger == new Facts { n: 1, active: true } else Reject(Limit)");
    assert!(p.guard_diagnostics().iter().all(|w| w.code != "STW01"));
}

#[test]
fn both_control_applications_use_the_imported_facts_and_reasons() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/controls");
    for app in ["invoice", "expenses"] {
        let p = load(&root.join(format!("{app}.stane"))).unwrap();
        let warnings = p.guard_diagnostics();
        assert!(warnings.iter().all(|w| w.code == "STW03"), "{warnings:?}");
        let rows = p.guard_coverage();
        assert_eq!(rows.iter().map(|row| row.passed).sum::<usize>(), p.scenario_count());
        let shared = rows.iter().find(|r| r.outcome == "Reject(Duplicate)").unwrap();
        assert!(shared.location.path.ends_with("finance.stane"));
        assert!(rows.last().unwrap().outcome.starts_with("Apply("));
        if app == "invoice" { assert!(warnings.is_empty()); }
    }
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn unsaved_entries_resolve_library_locations_and_never_update_files_or_locks() {
    let dir = std::env::temp_dir().join(format!("stane-lint-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let _cleanup = Temp(dir.clone());
    let path = dir.join("app.stane");
    let library = dir.join("finance.stane");
    let source = include_str!("../examples/controls/invoice.stane");
    let finance = include_str!("../examples/controls/finance.stane");
    fs::write(&path, source).unwrap();
    fs::write(&library, finance).unwrap();
    let file = lock(&path).unwrap();
    let original = fs::read(&file).unwrap();
    let edit = source.replace("use MatchLedger", "use MatchLedger\n    require not ledger.duplicate else Hold(NeedsApproval)");
    let p = load_buffer(&path, edit.as_bytes()).unwrap();
    let warnings = p.guard_diagnostics();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let w = &warnings[0];
    assert_eq!(w.code, "STW04");
    assert_eq!(w.location.path, path);
    let earlier = w.related.as_ref().unwrap();
    assert!(earlier.path.ends_with("finance.stane"));
    assert!(finance.lines().nth(earlier.line - 1).unwrap().contains("not duplicate"));
    assert!(load(&path).unwrap().guard_diagnostics().is_empty());
    fs::write(&library, format!("{finance}\n// changed")).unwrap();
    assert!(load_buffer(&path, edit.as_bytes()).unwrap_err().contains("ST141"));
    assert_eq!(fs::read(&file).unwrap(), original);
    assert_eq!(fs::read_to_string(&path).unwrap(), source);

    // Passing a field to every generated predicate is not a source-level read.
    let extra = "duplicate: Bool, reserved: Bool";
    let app = source.split_once("scenario ").unwrap().0.replace("duplicate: Bool", extra);
    fs::write(&library, finance.replace("duplicate: Bool", extra)).unwrap();
    fs::write(&path, &app).unwrap();
    lock(&path).unwrap();
    let p = load(&path).unwrap();
    let unused: Vec<_> = p.guard_diagnostics().into_iter().filter(|w| w.code == "STW01").collect();
    assert_eq!(unused.len(), 1);
    assert!(unused[0].message.contains("Facts.reserved"));
    let impossible = app.replace("use MatchLedger", "use MatchLedger require proposedPence < 1 else Reject(InvalidAmount)");
    let p = load_buffer(&path, impossible.as_bytes()).unwrap();
    let warning = p.guard_diagnostics().into_iter().find(|w| w.code == "STW05").unwrap();
    assert!(warning.related.unwrap().path.ends_with("finance.stane"));
}

#[test]
fn cli_strict_mode_and_coverage_share_locations_and_omit_private_values() {
    let run = |args: &[&str], code: i32| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_stane"))
            .current_dir(env!("CARGO_MANIFEST_DIR")).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        let text = format!("{}{}", String::from_utf8(output.stdout).unwrap(),
                           String::from_utf8(output.stderr).unwrap());
        for secret in ["100000000", "200000000", "Check the instrument", "reading"] {
            assert!(!text.contains(secret));
        }
        text
    };
    let file = "examples/guards/screen.stane";
    let normal = run(&["lint", file], 0);
    assert_eq!(normal, run(&["lint", "--deny-warnings", file], 1));
    let coverage = run(&["coverage", file], 1);
    assert_eq!(normal.matches("STW03").count(), 4);
    assert_eq!(coverage.matches("expected=0 passed=0").count(), 4);
    for warning in load(Path::new(file)).unwrap().guard_diagnostics() {
        let loc = warning.location;
        let point = format!("screen.stane:{}:{}:", loc.line, loc.column);
        assert!(normal.contains(&point) && coverage.contains(&point));
    }
    run(&["lint", "--deny-warnings"], 2);
    run(&["coverage", "examples/controls/invoice.stane"], 0);
}

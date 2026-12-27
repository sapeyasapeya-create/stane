//! Executable counterparts to the portable vectors in tests/language.json.
//! Semantics are future work. L03 is grammatical but selects an unknown edition.
use stane::{check_syntax, parse_syntax};
use std::process::Command;

const REVIEW: &str = include_str!("fixtures/review.stane");
const PUBLISH: &str = include_str!("fixtures/publish.stane");

#[test]
fn language_vectors() {
    let crlf = format!("// Review\n{REVIEW}").replace('\n', "\r\n") + "// EOF";
    let missing_brace = REVIEW.trim_end().strip_suffix('}').unwrap();
    let missing_grant = REVIEW.replace(
        "return report",
        "publish report to \"docs/review.md\"\n    return report",
    );
    let cases = [
        ("L01", REVIEW.to_owned(), "OK"),
        ("L02", crlf, "OK"),
        ("L03", REVIEW.replace("\"0.1\"", "\"0.2\""), "OK"),
        ("L04", REVIEW.replace("calls 1", "calls 01"), "ST100"),
        ("L05", REVIEW.replace("local/review", r"local\qreview"), "ST100"),
        ("L06", missing_brace.to_owned(), "ST101"),
        ("L07", REVIEW.replace("ask(diff)", "ask(report)"), "OK"),
        ("L08", REVIEW.replace("16000", "\"16000\""), "OK"),
        ("L09", REVIEW.replace("ask(diff)", "ask(nonempty(diff))"), "OK"),
        ("L10", REVIEW.replace("deny { create }", "deny { infer }"), "OK"),
        ("L11", missing_grant, "OK"),
        ("L12", PUBLISH.replace("calls 2", "calls 1"), "OK"),
        ("L13", PUBLISH.replace("docs/review.md", "../review.md"), "OK"),
        ("L14", PUBLISH.replace("publish final", "publish draft"), "OK"),
        ("L15", PUBLISH.to_owned(), "OK"),
    ];
    for (id, source, syntax) in cases {
        let result = parse_syntax(source.as_bytes());
        assert_eq!(result.map_or_else(|e| e.code, |_| "OK"), syntax, "{id}");
        let result = check_syntax(source.as_bytes());
        let expected = if id == "L03" { "ST102" } else { syntax };
        assert_eq!(result.map_or_else(|e| e.code, |_| "OK"), expected, "{id}");
    }
}

#[test]
fn cli_parses_all_examples() {
    let output = Command::new(env!("CARGO_BIN_EXE_stane"))
        .args([
            "syntax",
            "tests/fixtures/review.stane",
            "tests/fixtures/publish.stane",
            "tests/fixtures/standalone.stane",
            "tests/fixtures/solution-inventory.stane",
            "tests/fixtures/manual-qa.stane",
            "tests/fixtures/compare-models.stane",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(String::from_utf8(output.stdout).unwrap().lines().count(), 6);
}

#[test]
fn cli_reports_diagnostics_and_continues_to_the_next_file() {
    let output = Command::new(env!("CARGO_BIN_EXE_stane"))
        .args(["syntax", "docs/grammar/contract.ebnf", "tests/fixtures/review.stane"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8(output.stderr).unwrap().contains("ST100"));
    assert!(String::from_utf8(output.stdout).unwrap().contains("syntax OK"));
}

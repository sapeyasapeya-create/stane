//! Compile workflow source without executing agents or tools.
use stane::workflow::compile;
use stane::Diagnostic;
use std::{fs, path::Path, process::Command};

const FILE: &str = "tests/fixtures/workflows/submit.stane";

fn source() -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(FILE)).unwrap()
}

fn reject(text: &str) -> Diagnostic {
    match compile(text.as_bytes()) {
        Ok(_) => panic!("accepted invalid workflow\n{text}"),
        Err(d) => d,
    }
}

fn reject_edits(edits: &[(&str, &str)]) {
    let original = source();
    for &(from, to) in edits {
        let edited = original.replacen(from, to, 1);
        assert_ne!(edited, original, "missing fixture text {from}");
        reject(&edited);
    }
}

#[test]
fn approved_workflow_and_shorter_renamed_variant_compile() {
    let original = source();
    assert_eq!(compile(original.as_bytes()).unwrap().name(), "Submit");
    let short = original
        .replace("Submit", "Lodge")
        .replace("calls 4", "calls 3")
        .replace("let final = ask Intake<Review>(check)", "")
        .replace("assert accepted(final)", "")
        .replace("CreateTest(final)", "CreateTest(check)")
        .replace("Checker", "Verifier")
        .replace("CreateTest", "Send")
        .replace("draft", "candidate");
    assert_eq!(compile(short.as_bytes()).unwrap().name(), "Lodge");
    reject(&short.replace("calls 3", "calls 2"));
}

#[test]
fn roles_must_be_distinct_local_and_used() {
    reject_edits(&[
        ("agent Checker", "agent Intake"),
        ("\"checker\"", "\"intake\""),
        ("\"checker\"", "\"../checker\""),
        ("\"intake\"", "\"Intake\""),
        ("local(\"intake\")", "remote(\"intake\")"),
        ("tool CreateTest", "agent Spare = local(\"spare\") tool CreateTest"),
        ("agent Checker", "allow { create } agent Checker"),
        ("referrals/create-test", "../create-test"),
        ("referrals/create-test", "referrals/../create-test"),
        ("policy TestReferral", ""),
        ("let draft", "let item"),
        ("let check", "let draft"),
        ("let receipt", "let Intake"),
    ]);
}

#[test]
fn role_limit_counts_used_declarations() {
    // Insert a chain so every new role is used and each result is checked.
    for count in [8, 9] {
        let mut declarations = String::new();
        let mut steps = String::new();
        let mut input = String::from("check");
        for n in 3..=count {
            declarations.push_str(&format!("agent R{n} = local(\"role-{n}\")\n"));
            steps.push_str(&format!("let v{n} = ask R{n}<Review>({input})\n"));
            steps.push_str(&format!("assert accepted(v{n})\n"));
            input = format!("v{n}");
        }
        let text = source()
            .replace("tool CreateTest", &format!("{declarations}tool CreateTest"))
            .replace("calls 4", "calls 16")
            .replace("let final", &format!("{steps}let final"))
            .replace("Intake<Review>(check)", &format!("Intake<Review>({input})"));
        assert_eq!(compile(text.as_bytes()).is_ok(), count == 8);
    }
}

#[test]
fn reviews_must_consume_and_check_the_latest_value() {
    reject_edits(&[
        ("Intake<Proposal>(item)", "Intake<Review>(item)"),
        ("Intake<Proposal>(item)", "Intake<Proposal>(draft)"),
        ("Checker<Review>", "Checker<Proposal>"),
        ("Checker<Review>", "Missing<Review>"),
        ("Intake<Review>", "Checker<Review>"),
        ("Checker<Review>(draft)", "Checker<Review>(item)"),
        ("Intake<Review>(check)", "Intake<Review>(draft)"),
        ("assert accepted(check)", ""),
        ("assert accepted(final)", ""),
        ("accepted(check)", "accepted(draft)"),
        ("accepted(final)", "accepted(check)"),
        ("accepted(final)", "true"),
    ]);
}

#[test]
fn exactly_one_managed_action_must_return_its_own_receipt() {
    reject_edits(&[
        ("-> Receipt", "-> Review"),
        ("perform CreateTest", "perform OtherTool"),
        ("CreateTest(final)", "CreateTest(check)"),
        ("CreateTest(final)", "CreateTest(item)"),
        ("let receipt = perform CreateTest(final)", ""),
        ("return receipt", "return final"),
        ("return receipt", ""),
    ]);
    // Leave enough budget for a second dispatch so only the replay rule stops it.
    let replay = source().replace("calls 4", "calls 5").replace(
        "return receipt",
        "let again = perform CreateTest(final) return again",
    );
    reject(&replay);
}

#[test]
fn budgets_cover_every_ask_and_the_tool_within_fixed_limits() {
    for (key, current, first, last) in [
        ("calls", 4, 4, 16),
        ("input", 4096, 1, 65536),
        ("output", 2048, 1, 65536),
    ] {
        for limit in [first - 1, first, last, last + 1] {
            let text = source().replace(&format!("{key} {current}"), &format!("{key} {limit}"));
            assert_eq!(
                compile(text.as_bytes()).is_ok(),
                (first..=last).contains(&limit),
                "{key} {limit}"
            );
        }
    }
}

#[test]
fn invalid_input_has_original_byte_spans() {
    reject("");
    reject(&source().replace("\"next\"", "\"0.1\""));
    let original = source();
    let short = original.trim_end().strip_suffix('}').unwrap();
    let eof = reject(short);
    assert_eq!((eof.start, eof.end), (short.len(), short.len()));
    reject(&format!("{original} return receipt"));
    let prefix = format!("// caf\u{00e9}\r\n{original}");
    let bad = reject(&format!("{prefix}@"));
    assert_eq!((bad.start, bad.end), (prefix.len(), prefix.len() + 1));
}

#[test]
fn syntax_cli_identifies_submit() {
    let output = Command::new(env!("CARGO_BIN_EXE_stane"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["syntax", FILE])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(String::from_utf8(output.stdout).unwrap().contains("Submit"));
}

//! Policy compiler and CLI only. No broker, model or external service is needed.
use stane::policy::{compile, Access};
use stane::MAX_SOURCE_BYTES;
use std::{fs, path::Path, process::Command};

const FILE: &str = "tests/fixtures/policies/referrals.stane";

fn approved() -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(FILE)).unwrap()
}

#[test]
fn approved_policy_only_permits_listed_values() {
    let policy = compile(approved().as_bytes()).unwrap();
    assert_eq!(policy.name, "TestReferral");
    assert_eq!(policy.revision, 7);
    assert_eq!(policy.read, Access::Shared);
    assert_eq!(policy.write, Access::Exclusive);
    for (field, allowed, refused) in [
        ("principal", "client", "admin"),
        ("operation", "CREATE", "create"),
        ("destination", "test", "production"),
        ("category", "housing", "housing "),
        ("category", "benefits", "health"),
    ] {
        assert!(policy.permits(field, allowed));
        assert!(!policy.permits(field, refused));
    }
    assert!(!policy.permits("extra", "client"));
    assert!(policy.evidence_matches("benefits", "benefits"));
    assert!(!policy.evidence_matches("housing", "benefits"));
    assert!(!policy.evidence_matches("health", "health"));
}

#[test]
fn source_changes_narrow_access_and_evidence() {
    let source = approved()
        .replace("revision 7", "revision 8")
        .replace("read shared", "read exclusive")
        .replace("write exclusive", "write deny")
        .replace(
            "review == category",
            "review == category && review == \"housing\"",
        );
    let policy = compile(source.as_bytes()).unwrap();
    assert_eq!(policy.revision, 8);
    assert_eq!(policy.read, Access::Exclusive);
    assert_eq!(policy.write, Access::Deny);
    assert!(policy.evidence_matches("housing", "housing"));
    assert!(!policy.evidence_matches("benefits", "benefits"));
    assert!(!policy.evidence_matches("housing", "benefits"));
}

#[test]
fn clauses_can_be_reordered_and_alternatives_stay_with_their_field() {
    let source = approved()
        .replace("read shared", "read deny")
        .replace(
            "requires principal == \"client\"",
            "requires operation == \"INSPECT\" || operation == \"CREATE\"",
        )
        .replace(
            "requires operation == \"CREATE\"",
            "requires principal == \"client\"",
        );
    let policy = compile(source.as_bytes()).unwrap();
    assert_eq!(policy.read, Access::Deny);
    assert!(policy.permits("operation", "INSPECT"));
    assert!(!policy.permits("principal", "INSPECT"));
}

#[test]
fn references_require_the_exact_prefix_and_ascii_digit_count() {
    let source = approved();
    let policy = compile(source.as_bytes()).unwrap();
    assert!(policy.matches_reference("DEMO-0042"));
    for id in [
        "demo-0042",
        "DEMO-042",
        "DEMO-00042",
        "DEMO-00a2",
        "DEMO-00\u{ff14}\u{ff12}",
    ] {
        assert!(!policy.matches_reference(id), "{id}");
    }
    for digits in [1, 16] {
        let pattern = format!("CASE-{}", "#".repeat(digits));
        let changed = source.replace("DEMO-####", &pattern);
        let policy = compile(changed.as_bytes()).unwrap();
        assert!(policy.matches_reference(&format!("CASE-{}", "0".repeat(digits))));
        assert!(!policy.matches_reference("DEMO-0042"));
    }
}

#[test]
fn missing_safeguards_and_duplicate_requirements_fail_closed() {
    let source = approved();
    for line in source.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let missing = source.replacen(line, "", 1);
        assert!(compile(missing.as_bytes()).is_err(), "omitted {line}");
        if line.starts_with("requires ") {
            let duplicate = source.replace(line, &format!("{line}\n    {line}"));
            assert!(compile(duplicate.as_bytes()).is_err(), "repeated {line}");
        }
    }
}

#[test]
fn malformed_or_weakened_rules_are_rejected() {
    let source = approved();
    for (old, new) in [
        ("\"next\"", "\"0.1\""),
        ("revision 7", "revision 0"),
        ("revision 7", "revision 4294967296"),
        ("read shared", "read sometimes"),
        ("write exclusive", "write shared"),
        ("approval once", "approval always"),
        ("on unknown hold", "on unknown retry"),
        ("DEMO-####", "demo-####"),
        ("DEMO-####", "DEMO-"),
        ("DEMO-####", "COM#"),
        ("DEMO-####", "LPT#"),
        ("DEMO-####", "DEMO-##-##"),
        ("DEMO-####", "DEMO-#################"),
        ("\"benefits\"", "\"housing\""),
        ("\"client\"", "\"\""),
        ("category == \"benefits\"", "principal == \"admin\""),
        ("review == category", "review == \"housing\""),
        (
            "review == category",
            "review == category || review == \"housing\"",
        ),
        ("}", "requires extra == \"client\" }"),
    ] {
        assert!(source.contains(old));
        assert!(compile(source.replace(old, new).as_bytes()).is_err(), "{new}");
    }
}

#[test]
fn input_limits_and_diagnostics_use_original_byte_offsets() {
    assert!(compile(b"").is_err());
    let source = approved();
    let short = source.trim_end().strip_suffix('}').unwrap();
    let eof = compile(short.as_bytes()).unwrap_err();
    assert_eq!((eof.start, eof.end), (short.len(), short.len()));
    assert!(compile(format!("{source} policy").as_bytes()).is_err());

    let bad = source.replace("write exclusive", "write shared");
    let d = compile(bad.as_bytes()).unwrap_err();
    assert_eq!(d.code, "ST130");
    assert_eq!(d.start, bad.find("write shared").unwrap() + "write ".len());
    assert_eq!(&bad[d.start..d.end], "shared");

    let mut bytes = format!("// caf\u{00e9}\r\n{source}").into_bytes();
    let offset = bytes.len();
    bytes.push(0xff);
    let invalid = compile(&bytes).unwrap_err();
    assert_eq!((invalid.start, invalid.end), (offset, offset + 1));
    bytes.truncate(offset);
    bytes.resize(MAX_SOURCE_BYTES, b' ');
    compile(&bytes).unwrap();
    bytes.push(b' ');
    assert!(compile(&bytes).is_err());
}

#[test]
fn syntax_command_identifies_the_approved_policy() {
    let output = Command::new(env!("CARGO_BIN_EXE_stane"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["syntax", FILE])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(String::from_utf8(output.stdout)
        .unwrap()
        .contains("TestReferral"));
}

#[test]
fn preview_explains_a_match_and_refuses_other_destinations_and_evidence() {
    for (destination, review, exit, message) in [
        ("test", "housing", 0, "MATCH TestReferral"),
        ("prod", "housing", 3, "DENY WrongDestination"),
        ("test", "benefits", 3, "DENY EvidenceMismatch"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_stane"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["preview", FILE, "client", "CREATE", destination, "DEMO-0042", "housing", review])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(exit), "{:?}", output.stderr);
        let response = String::from_utf8(output.stdout).unwrap();
        assert!(response.contains(message), "{response}");
        assert!(response.contains("preview only"));
    }
}

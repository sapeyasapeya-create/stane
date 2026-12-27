//! The policy journal must not reinterpret a grant using today's libraries.
use stane::program::{archive, compile_archive, lock, MAX_ARCHIVE_BYTES};
use std::fs;

const ENTRY: &str = r#"stane "next"
import rules::{answer}
fn main() -> Int { return answer() }
test "reviewed result" { assert main() == 7 }"#;
const RULES: &str = r#"stane "next"
module rules
import limits::{limit}
pub fn answer() -> Int { return limit() }"#;
const LIMITS: &str = r#"stane "next"
module limits
pub fn limit() -> Int { return 7 }"#;

// Rebuild arbitrary frames for negative tests without a file resolver.
fn pack(units: &[(&str, &str)]) -> Vec<u8> {
    let mut data = b"\0stane-archive\x01".to_vec();
    for (name, source) in units {
        data.extend_from_slice(&(name.len() as u16).to_be_bytes());
        data.extend_from_slice(name.as_bytes());
        data.extend_from_slice(&(source.len() as u32).to_be_bytes());
        data.extend_from_slice(source.as_bytes());
    }
    data
}

#[test]
fn capture_requires_a_current_lock_and_replay_never_needs_the_project() {
    let root = std::env::temp_dir().join(format!("stane-archive-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let entry = root.join("local.stane");
    let plain = b"stane \"next\" fn main() -> Int { return 5 }";
    fs::write(&entry, plain).unwrap();
    assert_eq!(archive(&entry).unwrap().as_slice(), plain);
    assert_eq!(compile_archive(plain).unwrap().evaluate("main", None).unwrap(), "5");
    fs::write(&entry, ENTRY).unwrap();
    fs::write(root.join("rules.stane"), RULES).unwrap();
    fs::write(root.join("limits.stane"), LIMITS).unwrap();
    assert!(archive(&entry).unwrap_err().contains("ST141"));
    lock(&entry).unwrap();
    let reviewed = archive(&entry).unwrap();
    assert_eq!(reviewed, pack(&[("", ENTRY), ("rules", RULES), ("limits", LIMITS)]));
    assert_eq!(archive(&entry).unwrap(), reviewed);

    fs::write(root.join("limits.stane"), LIMITS.replace('7', "8")).unwrap();
    assert!(archive(&entry).unwrap_err().contains("ST141"));
    lock(&entry).unwrap();
    let changed = archive(&entry).unwrap();
    fs::remove_dir_all(root).unwrap();

    for (bytes, value, success) in [(&reviewed, "7", true), (&changed, "8", false)] {
        let p = compile_archive(bytes).unwrap();
        assert_eq!(p.evaluate("main", None).unwrap(), value);
        assert_eq!(p.run_tests()[0].failure.is_none(), success);
    }
}

#[test]
fn malformed_extra_duplicate_misnamed_or_cyclic_units_cannot_replay() {
    let units = [("", ENTRY), ("rules", RULES), ("limits", LIMITS)];
    let valid = pack(&units);
    for cut in 0..valid.len() {
        assert!(compile_archive(&valid[..cut]).is_err(), "accepted prefix of {cut} bytes");
    }
    for (name, source) in [
        ("rules", RULES),
        ("../limits", LIMITS),
        ("limits", RULES),
        ("limits", "stane \"next\" module limits import rules::{answer} pub fn limit() -> Int { return answer() }"),
    ] {
        let mut bad = units;
        bad[2] = (name, source);
        assert!(compile_archive(&pack(&bad)).is_err());
    }
    let mut extra = units.to_vec();
    extra.push(("limits", LIMITS));
    assert!(compile_archive(&pack(&extra)).is_err());
    let mut huge = valid;
    huge.resize(MAX_ARCHIVE_BYTES + 1, 0);
    assert!(compile_archive(&huge).unwrap_err().contains("ST142"));
    let mut malformed = pack(&[]);
    malformed.extend_from_slice(&[0, 0, 255, 255, 255, 255]);
    assert!(compile_archive(&malformed).is_err());
}

#[test]
fn replay_applies_the_same_total_source_budget_as_file_loading() {
    let mut entry = String::from("stane \"next\"\n");
    let mut libraries = Vec::new();
    for n in 0..8 {
        entry.push_str(&format!("import m{n}::{{v{n}}}\n"));
        let mut source = format!("stane \"next\" module m{n} pub fn v{n}() -> Int {{ return 1 }} //");
        source.push_str(&" ".repeat(stane::MAX_SOURCE_BYTES - source.len()));
        libraries.push((format!("m{n}"), source));
    }
    entry.push_str("fn main() -> Int { return v0() }");
    let mut units = vec![("", entry.as_str())];
    units.extend(libraries.iter().map(|(name, body)| (name.as_str(), body.as_str())));
    let blob = pack(&units);
    assert!(blob.len() < MAX_ARCHIVE_BYTES);
    assert!(compile_archive(&blob).unwrap_err().contains("ST130"));
}

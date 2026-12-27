//! Exercise module loading through the installed CLI's file boundary. Each
//! test gets a private project so no test needs the network or a shared cache.
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "stane-modules-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn source(&self, path: &str, body: &str) {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, format!("stane \"next\"\n{body}\n")).unwrap();
    }

    fn cli(&self, args: &[&str], success: bool) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_stane"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap();
        let code = output.status.code();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            if success { code == Some(0) } else { matches!(code, Some(1 | 2)) },
            "{args:?} exited {code:?}: {text}"
        );
        text
    }

    fn lock(&self) -> Vec<u8> {
        self.cli(&["lock", "app.stane"], true);
        fs::read(self.0.join("app.stane.lock")).unwrap()
    }

    fn reject_unlocked(&self) {
        for action in ["check", "syntax", "test"] {
            self.cli(&[action, "app.stane"], false);
        }
        self.cli(&["eval", "app.stane", "main"], false);
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const APP: &str = r#"import rules::{answer}
fn main() -> Int { return answer() }
test "entry" { assert main() == 7 }"#;
const RULES: &str = "module rules\npub fn answer() -> Int { return 7 }";

#[test]
fn locks_are_explicit_reproducible_and_cover_transitive_source_bytes() {
    let p = Project::new();
    p.source("app.stane", APP);
    p.source("rules.stane", "module rules\nimport leaf::{count}\npub fn answer() -> Int { return count() }");
    let leaf = "module leaf\npub fn count() -> Int { return 7 }";
    p.source("leaf.stane", leaf);
    let lock = p.0.join("app.stane.lock");
    p.reject_unlocked();
    assert!(!lock.exists());
    let reviewed = p.lock();
    assert_eq!(p.lock(), reviewed);
    p.cli(&["check", "app.stane"], true);
    p.cli(&["test", "app.stane"], true);
    assert_eq!(p.cli(&["eval", "app.stane", "main"], true).trim(), "7");

    // No change in behaviour. Even this edit needs an explicit new snapshot.
    p.source("leaf.stane", &format!("{leaf}\n// revised"));
    p.reject_unlocked();
    assert_eq!(fs::read(&lock).unwrap(), reviewed);
    let updated = p.lock();
    assert_ne!(updated, reviewed);
    p.cli(&["check", "app.stane"], true);
    fs::write(&lock, &updated[..updated.len() - 1]).unwrap();
    p.reject_unlocked();
    fs::write(&lock, &updated).unwrap();
    p.source("leaf.stane", "module leaf\npub fn count() -> Int { return false }");
    p.cli(&["lock", "app.stane"], false);
    assert_eq!(fs::read(&lock).unwrap(), updated);
}

#[test]
fn a_diamond_shares_one_record_and_one_test_but_keeps_private_helpers_separate() {
    let p = Project::new();
    p.source("model.stane", r#"module model
pub type Row { number: Int }
test "model" { let row = new Row { number: 4 } assert row.number == 4 }"#);
    p.source("lib/build.stane", r#"module lib::build
import model::{Row}
fn offset() -> Int { return 2 }
pub fn make() -> Row { return new Row { number: offset() } }"#);
    p.source("lib/read.stane", r#"module lib::read
import model::{Row}
fn offset() -> Int { return 5 }
pub fn extract(row: Row) -> Int { return row.number + offset() }"#);
    p.source("app.stane", r#"import lib::build::{make}
import lib::read::{extract}
fn main() -> Int { return extract(make()) }
test "entry" { assert main() == 7 }"#);
    p.lock();
    assert_eq!(p.cli(&["eval", "app.stane", "main"], true).trim(), "7");
    assert!(p.cli(&["test", "app.stane"], true).contains("2 passed, 0 failed"));
    p.cli(&["eval", "app.stane", "offset"], false);
}

#[test]
fn identical_spelling_and_fields_do_not_unify_unrelated_record_types() {
    let p = Project::new();
    p.source("left.stane", r#"module left
pub type Row { number: Int }
pub fn make() -> Row { return new Row { number: 1 } }"#);
    p.source("right.stane", r#"module right
pub type Row { number: Int }
pub fn read(r: Row) -> Int { return r.number }"#);
    p.source("app.stane", r#"import left::{make}
import right::{read}
fn main() -> Int { return read(make()) }"#);
    p.cli(&["lock", "app.stane"], false);
}

#[test]
fn public_enums_and_records_cross_the_literal_boundary_without_enabling_expressions() {
    let p = Project::new();
    p.source("rules.stane", r#"module rules
pub type Batch { size: Int }
pub enum Decision { Send, Hold(Int) }
pub fn check(b: Batch) -> Decision {
    if b.size > 2 { return Decision.Hold(b.size) }
    return Decision.Send
}"#);
    p.source("app.stane", r#"import rules::{Batch, Decision, check}
fn main(b: Batch) -> Decision { return check(b) }
test "case" {
    match main(new Batch { size: 3 }) {
        Decision.Hold(n) => { assert n == 3 }
        Decision.Send => { assert false }
    }
}"#);
    p.lock();
    p.cli(&["test", "app.stane"], true);
    let data = p.0.join("batch.txt");
    let args = ["eval", "app.stane", "main", "batch.txt"];
    fs::write(&data, "new Batch { size: 3 }").unwrap();
    assert_eq!(p.cli(&args, true).trim(), "Decision.Hold(3)");
    fs::write(&data, "new Batch { size: 2 + 1 }").unwrap();
    assert!(p.cli(&args, false).contains("batch.txt:1:"));
}

#[test]
fn private_unselected_and_transitive_symbols_are_not_in_scope() {
    let p = Project::new();
    p.source("leaf.stane", "module leaf\npub fn count() -> Int { return 7 }");
    p.source("rules.stane", r#"module rules
import leaf::{count}
fn secret() -> Int { return count() }
pub fn answer() -> Int { return secret() }
pub fn extra() -> Int { return 9 }"#);
    p.source("app.stane", APP);
    p.lock();
    for invalid in [
        APP.replace("answer()", "secret()"),
        APP.replace("answer()", "extra()"),
        APP.replace("answer()", "count()"),
        APP.replace("{answer}", "{answer, secret}"),
        APP.replace("{answer}", "{answer, count}"),
        APP.replace("{answer}", "{answer, answer}"),
        APP.replace("{answer}", "{answer, absent}"),
        APP.replace("fn main", "fn answer() -> Int { return 1 } fn main"),
        APP.replace("fn main", "import rules::{answer} fn main"),
    ] {
        p.source("app.stane", &invalid);
        p.cli(&["lock", "app.stane"], false);
    }
}

#[test]
fn missing_misnamed_cyclic_and_impure_libraries_cannot_be_locked() {
    let p = Project::new();
    p.source("app.stane", APP);
    p.cli(&["lock", "app.stane"], false);
    p.source("other.stane", "module other\nimport rules::{answer}\npub fn f() -> Int { return answer() }");
    for body in [
        RULES.replace("module rules", "module wrong"),
        RULES.replace("module rules", ""),
        RULES.replace("pub fn", "import other::{f}\npub fn"),
        RULES.replace("pub fn", "import rules::{answer}\npub fn"),
        format!("{RULES}\ntype A {{ x: Int }}\nagent Echo(a: A) -> A {{ return new A {{ x: a.x }} }}"),
        format!("{RULES}\ntype A {{ x: Int }}\nenum D {{ Yes }}\nworkflow Decide(a: A) -> D {{ return D.Yes }}"),
        format!("{RULES}\ntype A {{ k: Text, c: Text }}\ntool Send(a: A) -> Receipt = managed(\"a/b\") key k category c"),
    ] {
        p.source("rules.stane", &body);
        p.cli(&["lock", "app.stane"], false);
    }
    assert!(!p.0.join("app.stane.lock").exists());
}

#[test]
fn diagnostics_use_the_file_that_owns_the_failing_expression() {
    let p = Project::new();
    p.source("app.stane", APP);
    let bad = "module rules\npub fn answer() -> Int {\n    return 7 / 0\n}";
    p.source("rules.stane", &bad.replace("7 / 0", "true"));
    let error = p.cli(&["lock", "app.stane"], false);
    assert!(error.contains("rules.stane:4:"), "{error}");
    p.source("rules.stane", bad);
    p.lock();
    for args in [&["eval", "app.stane", "main"][..], &["test", "app.stane"]] {
        let error = p.cli(args, false);
        assert!(error.contains("rules.stane:4:"), "{error}");
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_cannot_import_source_outside_the_entry_directory() {
    let p = Project::new();
    p.source("nested/app.stane", APP);
    p.source("rules.stane", RULES);
    std::os::unix::fs::symlink("../rules.stane", p.0.join("nested/rules.stane")).unwrap();
    p.cli(&["lock", "nested/app.stane"], false);
    fs::remove_file(p.0.join("nested/rules.stane")).unwrap();
    p.source("nested/rules.stane", RULES);
    p.cli(&["lock", "nested/app.stane"], true);
}

#[test]
fn imported_templates_keep_their_identity_and_accept_nested_lists() {
    let p = Project::new();
    p.source("rules.stane", r#"module rules
pub type Page<T> { rows: List<List<T>> }
pub fn first(p: Page<Int>) -> Int {
    let row: List<Int> = recover(at(p.rows, 0), [])
    return recover(at(row, 0), 0)
}"#);
    p.source("app.stane", r#"import rules::{Page, first}
fn main(p: Page<Int>) -> Int { return first(p) }
test "empty" { assert main(new Page<Int> { rows: [[]] }) == 0 }"#);
    p.lock();
    p.cli(&["test", "app.stane"], true);
    fs::write(p.0.join("input.txt"), "new Page { rows: [[3], [4, 5]] }").unwrap();
    assert_eq!(p.cli(&["eval", "app.stane", "main", "input.txt"], true).trim(), "3");
    p.source("app.stane", r#"import rules::{first}
type Page<T> { rows: List<List<T>> }
fn main(p: Page<Int>) -> Int { return first(p) }"#);
    assert!(p.cli(&["lock", "app.stane"], false).contains("ST120"));
}

#[test]
fn graph_limits_apply_even_if_each_file_is_small_and_well_typed() {
    let p = Project::new();
    let mut imports = String::new();
    for n in 0..32 {
        p.source(&format!("m{n}.stane"), &format!("module m{n}\npub fn f{n}() -> Int {{ return {n} }}"));
        imports.push_str(&format!("import m{n}::{{f{n}}}\n"));
    }
    p.source("app.stane", &format!("{imports}fn main() -> Int {{ return f0() }}"));
    assert!(p.cli(&["lock", "app.stane"], false).contains("ST130"));
    assert!(!p.0.join("app.stane.lock").exists());
}

//! Cross-entry audits compare compiled guard metadata without evaluating fixtures.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

fn audit(root: &Path, entries: &[&str], status: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_stane"))
        .current_dir(root)
        .arg("audit-guards")
        .args(entries)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    if status == 2 {
        assert!(output.stdout.is_empty(), "partial audit {output:?}");
        assert!(!output.stderr.is_empty());
    } else {
        assert!(output.stderr.is_empty(), "{output:?}");
    }
    output
}

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "stane-audit-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn guard(&self, file: &str, name: &str, register: &str, operation: &str, destination: &str) {
        // Both the assertion and the scenario fail if accidentally run.
        let source = format!(r#"stane "next"
type Args {{ note: Text }}
type Facts {{ available: Bool }}
enum Reason {{ Missing }}
guard {name}(request: Args) {{
    facts ledger: Facts from {register}
    require available else Hold(Missing)
    permit {operation} on {destination} once expires 30s
    audit DecisionRecord
}}
test "private test" {{ assert false }}
scenario "private title" {{
    request new Args {{ note: "private message" }}
    facts new Facts {{ available: false }}
    approved true
    expect Apply({operation})
}}"#);
        fs::write(self.0.join(file), source).unwrap();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn real_entries_share_an_action_despite_different_registers_and_write_syntax() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let invoice = "examples/controls/invoice.stane";
    let expenses = "examples/controls/expenses.stane";
    let other = "examples/guards/invoice.stane";
    let clear = audit(root, &[invoice, expenses, "./examples/controls/invoice.stane"], 0);
    assert_eq!(clear.stdout, b"No overlapping actions in the selected guards.\n");
    let overlap = audit(root, &[other, expenses, invoice, invoice], 1);
    let report = String::from_utf8(overlap.stdout).unwrap().replace('\\', "/");
    assert_eq!(report, format!(
        "REVIEW REQUIRED | 2 guards target QueueReview on localQueue\n  {invoice} | guard ReviewInvoice from FinanceRegister\n  {other} | guard ReviewInvoice from InvoiceRegister\n"
    ));
}

#[test]
fn groups_and_locations_are_stable_and_only_the_action_pair_matters() {
    let project = Project::new();
    project.guard("a.stane", "Start", "Ledger", "Send", "West");
    project.guard("b.stane", "Review", "Accounts", "Send", "West");
    project.guard("c.stane", "Start", "Ledger", "Send", "East");
    project.guard("d.stane", "Review", "Accounts", "Send", "East");
    project.guard("e.stane", "Start", "Ledger", "Archive", "West");
    fs::create_dir(project.0.join("sub")).unwrap();
    let alias = "sub/../a.stane";
    audit(&project.0, &[alias, "a.stane", "c.stane", "e.stane"], 0);
    let mut entries = ["b.stane", "c.stane", alias, "a.stane", "d.stane", "e.stane"];
    let first = audit(&project.0, &entries, 1);
    entries.reverse();
    assert_eq!(first.stdout, audit(&project.0, &entries, 1).stdout);
    assert_eq!(String::from_utf8(first.stdout).unwrap(), concat!(
        "REVIEW REQUIRED | 2 guards target Send on East\n",
        "  c.stane | guard Start from Ledger\n",
        "  d.stane | guard Review from Accounts\n",
        "REVIEW REQUIRED | 2 guards target Send on West\n",
        "  a.stane | guard Start from Ledger\n",
        "  b.stane | guard Review from Accounts\n",
    ));
}

#[test]
fn a_missing_or_stale_lock_invalidates_the_whole_report_without_refreshing_it() {
    let project = Project::new();
    project.guard("a.stane", "First", "Ledger", "Send", "Queue");
    project.guard("b.stane", "Second", "Ledger", "Send", "Queue");
    let invoice = project.0.join("invoice.stane");
    let finance = project.0.join("finance.stane");
    let lock = project.0.join("invoice.stane.lock");
    fs::write(&invoice, include_bytes!("../examples/controls/invoice.stane")).unwrap();
    fs::write(&finance, include_bytes!("../examples/controls/finance.stane")).unwrap();
    let entries = ["a.stane", "b.stane", "invoice.stane"];
    let missing = audit(&project.0, &entries, 2);
    assert!(String::from_utf8_lossy(&missing.stderr).contains("ST141"));
    assert!(!lock.exists());
    stane::program::lock(&invoice).unwrap();
    let original = fs::read(&lock).unwrap();
    audit(&project.0, &entries, 1);
    let edited = format!("{}\n// private change\n", include_str!("../examples/controls/finance.stane"));
    fs::write(&finance, edited).unwrap();
    let stale = audit(&project.0, &entries, 2);
    let diagnostic = String::from_utf8(stale.stderr).unwrap();
    assert!(diagnostic.contains("ST141") && !diagnostic.contains("private"));
    assert_eq!(fs::read(&lock).unwrap(), original);
}

#[test]
fn requires_explicit_valid_guard_entries() {
    let project = Project::new();
    fs::write(project.0.join("pure.stane"), "stane \"next\" fn f() -> Bool { return true }").unwrap();
    fs::write(project.0.join("library.stane"), "stane \"next\" module library pub fn f() -> Bool { return true }").unwrap();
    fs::write(project.0.join("bad.stane"), "stane \"next\" guard").unwrap();
    let usage = audit(&project.0, &[], 2);
    assert!(String::from_utf8_lossy(&usage.stderr).contains("stane audit-guards"));
    for file in [".", "missing.stane", "bad.stane", "--all"] {
        audit(&project.0, &[file], 2);
    }
    for file in ["pure.stane", "library.stane"] {
        let invalid = audit(&project.0, &[file], 2);
        assert!(String::from_utf8_lossy(&invalid.stderr).contains("expected an application guard"));
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_cannot_bypass_the_regular_entry_check() {
    let project = Project::new();
    project.guard("real.stane", "Review", "Ledger", "Send", "West");
    std::os::unix::fs::symlink("real.stane", project.0.join("link.stane")).unwrap();
    let invalid = audit(&project.0, &["real.stane", "link.stane"], 2);
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("expected a regular .stane entry"));
}

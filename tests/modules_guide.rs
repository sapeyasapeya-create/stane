//! Keep the beginner's snippets, CLI commands and recovery exercise in sync.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const LESSON: &str = include_str!("../docs/guides/modules.md");

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn example(name: &str) -> PathBuf {
    root().join("examples/modules").join(name)
}

fn run(dir: &Path, args: &[&str], code: i32) -> String {
    let command = format!("cargo run --quiet --locked --offline -- {}", args.join(" "));
    assert!(LESSON.lines().any(|line| line == command), "{command}");
    let result = Command::new(env!("CARGO_BIN_EXE_stane"))
        .current_dir(dir).args(args).output().unwrap();
    assert_eq!(result.status.code(), Some(code), "{command}: {result:?}");
    String::from_utf8(if code == 0 { result.stdout } else { result.stderr }).unwrap()
}

#[test]
fn excerpts_match_the_programs_up_to_their_tests() {
    let guide = LESSON.replace("\r\n", "\n");
    for name in ["notices.stane", "review.stane", "publish.stane", "schedule.stane", "publish.txt"] {
        let body = fs::read_to_string(example(name)).unwrap().replace("\r\n", "\n");
        let (lang, part) = if name.ends_with(".stane") {
            ("stane", body.split_once("\ntest \"").unwrap().0)
        } else {
            ("input", body.as_str())
        };
        let snippet = format!("```{lang}\n{}\n```", part.trim_end());
        assert!(guide.contains(&snippet), "{name}");
    }
}

#[test]
fn all_three_lesson_commands_print_the_expected_results() {
    for (entry, input, expected) in [
        ("publish.stane", "publish.txt", "Decision.Reject"),
        ("schedule.stane", "schedule.txt", "Decision.Accept"),
        ("cases/main.stane", "cases/input.txt",
            r#"Decision.Accept(new CloseCase { caseId: "CASE-0042", expectedVersion: 7 })"#),
    ] {
        let file = format!("examples/modules/{entry}");
        let data = format!("examples/modules/{input}");
        let out = run(root(), &["eval", &file, "main", &data], 0);
        assert_eq!(out.trim(), expected);
        assert!(LESSON.replace("\r\n", "\n").contains(&format!("```output\n{expected}\n```")));
    }
    let cases = run(root(), &["test", "examples/modules/cases/main.stane"], 0);
    assert!(cases.contains("8 passed, 0 failed"), "{cases}");
}

#[test]
fn the_two_edit_exercises_change_the_decisions() {
    for (entry, input, before, after, expected) in [
        ("schedule.stane", "schedule.txt", "minutes: 30", "minutes: 14", "Decision.Reject"),
        ("cases/main.stane", "cases/input.txt", "unresolved: 0", "unresolved: 2",
            "Decision.Hold(Reason.PendingWork(2))"),
    ] {
        let program = stane::program::load(&example(entry)).unwrap();
        let data = fs::read_to_string(example(input)).unwrap().replace(before, after);
        assert_eq!(program.evaluate("main", Some(data.as_bytes())).unwrap(), expected);
        assert!(LESSON.contains(expected));
    }
}

struct Sandbox(PathBuf);

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn private_name_and_dependency_edit_give_the_documented_diagnostics() {
    let path = std::env::temp_dir().join(format!("stane-modules-guide-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let sandbox = Sandbox(path);
    let dir = sandbox.0.join("practice");
    fs::create_dir(&dir).unwrap();
    for name in [
        "review.stane", "notices.stane", "schedule.stane", "publish.stane",
        "schedule.stane.lock", "publish.stane.lock",
    ] {
        fs::copy(example(name), dir.join(name)).unwrap();
    }
    let check = ["check", "practice/publish.stane", "practice/schedule.stane"];
    run(&sandbox.0, &check, 0);
    let path = dir.join("publish.stane");
    let source = fs::read_to_string(&path).unwrap();
    fs::write(&path, source.replace("review::{check}", "review::{check, valid}")).unwrap();
    let private = run(&sandbox.0, &check, 2);
    let message = "publish.stane:3:24: ST140 review does not export valid";
    assert!(private.contains(message) && LESSON.contains(message), "{private}");
    fs::write(path, source).unwrap();
    let lib = dir.join("review.stane");
    let mut source = fs::read_to_string(&lib).unwrap();
    source.push_str("// Reviewed for staff notices\n");
    fs::write(lib, source).unwrap();
    let stale = run(&sandbox.0, &check, 2);
    assert_eq!(stale.matches("ST141").count(), 2, "{stale}");
    run(&sandbox.0, &["lock", "practice/publish.stane"], 0);
    assert_eq!(run(&sandbox.0, &check, 2).matches("ST141").count(), 1);
    run(&sandbox.0, &["lock", "practice/schedule.stane"], 0);
    run(&sandbox.0, &check, 0);
    let tests = run(&sandbox.0, &["test", "practice/publish.stane", "practice/schedule.stane"], 0);
    assert!(tests.contains("12 passed, 0 failed"), "{tests}");
}

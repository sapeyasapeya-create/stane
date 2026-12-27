//! Exercise the published lessons directly so the Markdown stays executable.
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, io};

const FIRST: &str = include_str!("../docs/guides/first-program.md");
const SECOND: &str = include_str!("../docs/guides/add-an-agent.md");
const CONTACT: &str = "organiser@example.test";
const NOTICE: &str = concat!(
    "Announce Post club/post\n",
    "new Notice { board: \"members\", code: \"RUN-042\", title: \"Hill session\" }\n",
);

fn examples<const N: usize>(guide: &str) -> [String; N] {
    let mut blocks = Vec::new();
    let mut lines = guide.lines();
    while let Some(line) = lines.next() {
        if line != "```stane" {
            continue;
        }
        let mut block = String::new();
        loop {
            let line = lines.next().expect("unterminated Stane example");
            if line == "```" {
                break;
            }
            block.push_str(line);
            block.push('\n');
        }
        blocks.push(block);
    }
    assert_eq!(blocks.len(), N, "unexpected number of Stane examples");
    blocks.try_into().unwrap()
}

struct Lesson {
    root: PathBuf,
    input: String,
}

impl Lesson {
    fn new() -> Self {
        let [module, policy, approval, input] = examples::<4>(FIRST);
        assert!(input.contains(CONTACT));
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("stane-guide-{}-{id}", std::process::id());
            let path = std::env::temp_dir().join(name);
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create guide directory: {e}"),
            }
        };
        let lesson = Self { root, input };
        fs::write(lesson.root.join("first.stane"), module).unwrap();
        fs::write(lesson.root.join("policy.stane"), policy).unwrap();
        fs::write(lesson.root.join("approval.txt"), approval).unwrap();
        lesson
    }

    fn cli(&self, args: &[&str], status: i32) -> String {
        let result = Command::new(env!("CARGO_BIN_EXE_stane"))
            .current_dir(&self.root)
            .args(args)
            .output()
            .unwrap();
        let stdout = String::from_utf8(result.stdout).unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(!stdout.contains(CONTACT) && !stdout.contains("contact:"));
        assert!(!stderr.contains(CONTACT));
        assert_eq!(result.status.code(), Some(status), "{args:?}\n{stdout}\n{stderr}");
        stdout
    }

    fn init(&self, module: &str, dir: &str) {
        self.cli(&["syntax", module, "policy.stane"], 0);
        self.cli(&["init-tools", module, "policy.stane", "approval.txt", dir], 0);
        self.check_outbox(dir, 0);
    }

    fn check_outbox(&self, dir: &str, attempts: usize) {
        let outbox = self.root.join(dir).join("outbox");
        let log = fs::read_to_string(outbox.join("attempts")).unwrap();
        assert_eq!(log.lines().count(), attempts);
        assert!(!log.contains(CONTACT));
        let notice = outbox.join("RUN-042");
        if attempts == 0 {
            assert!(!notice.try_exists().unwrap());
        } else {
            assert_eq!(fs::read(notice).unwrap(), NOTICE.as_bytes());
        }
        // No additional output file can carry the omitted field.
        assert_eq!(fs::read_dir(outbox).unwrap().count(), 1 + attempts);
    }

    fn run(&self, module: &str, dir: &str, input: &str, status: i32) -> String {
        fs::write(self.root.join("input.txt"), input).unwrap();
        self.cli(&["run", module, dir, "Announce", "input.txt"], status)
    }

    fn exercise(&self, module: &str, dir: &str) -> String {
        self.init(module, dir);
        for (before, after, reason) in [
            ("places: 5", "places: 0", "AssertionFailed"),
            ("Hill session", "Extra session", "ApprovalMismatch"),
        ] {
            let edited = self.input.replace(before, after);
            assert_ne!(edited, self.input, "guide must include {before}");
            let denial = self.run(module, dir, &edited, 3);
            assert!(denial.contains(reason), "{denial}");
            self.check_outbox(dir, 0);
        }
        let success = self.run(module, dir, &self.input, 0);
        self.check_outbox(dir, 1);
        let replay = self.run(module, dir, &self.input, 3);
        assert!(replay.contains("AlreadyUsed"), "{replay}");
        self.check_outbox(dir, 1);
        success
    }
}

impl Drop for Lesson {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn first_program_creates_only_the_approved_notice() {
    Lesson::new().exercise("first.stane", "original");
}

#[test]
fn adding_an_agent_requires_a_fresh_lab_before_any_agent_can_run() {
    let lesson = Lesson::new();
    let [module] = examples::<1>(SECOND);
    fs::write(lesson.root.join("second.stane"), module).unwrap();
    lesson.init("first.stane", "original");
    let stopped = lesson.run("second.stane", "original", &lesson.input, 3);
    assert!(stopped.contains("WorkflowMismatch"), "{stopped}");
    assert_eq!(stopped.lines().count(), 1, "unexpected agent turn: {stopped}");
    lesson.check_outbox("original", 0);

    let output = lesson.exercise("second.stane", "extended");
    assert!(output.lines().any(|line| line == "Steward -> new Verdict { open: true }"));
}

#[test]
fn lesson_edits_fail_at_the_documented_type_and_field_checks() {
    let demo = Lesson::new();
    let [first, _, _, _] = examples::<4>(FIRST);
    let [second] = examples::<1>(SECOND);
    for (source, before, after, code) in [
        (first, "Post(notice)", "Post(event)", "ST120"),
        (second, "seats.places", "seats.contact", "ST110"),
    ] {
        let edited = source.replace(before, after);
        assert_ne!(edited, source);
        assert_eq!(stane::program::compile(edited.as_bytes()).unwrap_err().code, code);
        fs::write(demo.root.join("edited.stane"), edited).unwrap();
        demo.cli(&["syntax", "edited.stane"], 2);
    }
}

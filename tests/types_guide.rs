//! Keep the examples, literal inputs and printed decisions in the lesson executable.
use stane::program::{compile, EvalError};
use std::process::Command;

const GUIDE: &str = include_str!("../docs/guides/types.md");
const REVIEW: &str = include_str!("../examples/types/agent-review/main.stane");
const REQUEST: &str = include_str!("../examples/types/agent-review/input.txt");
const RETRY: &str = include_str!("../examples/types/retry-count/main.stane");

fn cli(args: &[&str]) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_stane"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .output()
        .unwrap();
    assert!(result.status.success(), "{args:?}: {result:?}");
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn lesson_prints_the_documented_answers_and_runs_the_three_native_tests() {
    let guide = GUIDE.replace("\r\n", "\n");
    for (name, expected) in [
        ("agent-review", "Decision.Hold(Reason.MissingReview)"),
        ("book-queue", r#"Some("B-16")"#),
        ("retry-count", "Ok(3)"),
    ] {
        let module = format!("examples/types/{name}/main.stane");
        let data = format!("examples/types/{name}/input.txt");
        for (kind, path) in [("stane", &module), ("input", &data)] {
            let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
            let body = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
            assert!(
                guide.contains(&format!("```{kind}\n{}\n```", body.trim_end())),
                "lesson differs from {path}"
            );
        }
        assert!(guide.contains(&format!("eval {module} main {data}")));
        assert!(guide.contains(&format!("```output\n{expected}\n```")));
        assert_eq!(cli(&["eval", &module, "main", &data]).trim(), expected);
    }
    let args = [
        "test",
        "examples/types/agent-review",
        "examples/types/book-queue",
        "examples/types/retry-count",
    ];
    assert!(guide.contains(&args.join(" ")));
    assert!(cli(&args).contains("3 passed, 0 failed"));
}

#[test]
fn missing_evidence_differs_from_invalid_input_and_a_changed_post() {
    let p = compile(REVIEW.as_bytes()).unwrap();
    let request = REQUEST.replace("\r\n", "\n");
    let saved = r#"Some(new Post { board: "staff", message: "Open at 9" })"#;
    let approved = request.replace("None", saved);
    for (data, answer) in [
        (approved.clone(), "Decision.Accept"),
        (
            approved.replacen("Open at 9", "Open at 8", 1),
            "Decision.Reject(Reason.ChangedPost)",
        ),
        (
            approved.replace("staff", "public"),
            "Decision.Reject(Reason.WrongBoard)",
        ),
        (
            approved.replace("Open at 9", "   "),
            "Decision.Reject(Reason.BlankMessage)",
        ),
    ] {
        assert_eq!(p.evaluate("main", Some(data.as_bytes())).unwrap(), answer);
    }
    for bad in [
        request.replace(",\n    approved: None", ""),
        request.replace("None", "null"),
        request.replace("None", "Some(true)"),
    ] {
        assert!(matches!(
            p.evaluate("main", Some(bad.as_bytes())),
            Err(EvalError::Input(_))
        ));
    }
    let missing = REVIEW.replace("Decision.Hold(pending) => { assert false }", "");
    assert!(compile(missing.as_bytes()).is_err());
}

#[test]
fn queue_checks_every_reservation_even_when_only_the_first_is_used() {
    let p = compile(include_bytes!("../examples/types/book-queue/main.stane")).unwrap();
    let empty = b"new Queue { reservations: [] }";
    assert_eq!(p.evaluate("main", Some(empty)).unwrap(), "None");
    let queue = include_str!("../examples/types/book-queue/input.txt");
    let bad_tail = queue.replace("\"B-22\"", "22");
    assert!(matches!(
        p.evaluate("main", Some(bad_tail.as_bytes())),
        Err(EvalError::Input(_))
    ));
}

#[test]
fn retry_errors_are_values_and_the_native_test_protects_zero() {
    let p = compile(RETRY.as_bytes()).unwrap();
    for (raw, answer) in [
        (r#""0""#, "Ok(0)"),
        (r#""1.5""#, "Err(Problem.Invalid)"),
        (r#""-1""#, "Err(Problem.OutOfRange)"),
        (r#""4""#, "Err(Problem.OutOfRange)"),
    ] {
        assert_eq!(p.evaluate("main", Some(raw.as_bytes())).unwrap(), answer);
    }
    assert!(matches!(
        p.evaluate("main", Some(b"3")),
        Err(EvalError::Input(_))
    ));

    let changed = RETRY.replace("count < 0", "count <= 0");
    let p = compile(changed.as_bytes()).unwrap();
    assert_eq!(p.evaluate("main", Some(br#"" 3 ""#)).unwrap(), "Ok(3)");
    assert_eq!(p.run_tests()[0].failure.as_ref().unwrap().code, "ST201");
}

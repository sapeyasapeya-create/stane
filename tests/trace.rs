use std::path::Path;
use std::process::Command;
use stane::program::{compile, load, EvalError};

fn cli(args: &[&str]) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_stane")).args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn package_inventory_exposes_only_published_library_names() {
    let text = cli(&["inspect", "examples/modules/publish.stane"]);
    for item in ["notices.stane", "review.stane", "module review exports check",
                 "pure main(notices::Review) -> notices::Decision", "6 native tests"] {
        assert!(text.contains(item), "{text}");
    }
    assert!(!text.contains("valid"));
    let p = load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/modules/publish.stane")).unwrap();
    assert!(p.signature("review::check").is_none());
    assert!(p.evaluate("review::valid", None).is_err());
    assert!(p.trace_html("review::check", None).is_err());
}

#[test]
fn the_cli_renders_real_branches_without_including_the_notice() {
    let html = cli(&["trace", "examples/modules/publish.stane", "main", "examples/modules/publish.txt"]);
    for item in ["<!doctype html>", "<h1>Reject</h1>", "review::check", "review::valid",
                 "review.stane:12:", "<code>false</code>", "review.stane:15:"] {
        assert!(html.contains(item), "{html}");
    }
    for secret in ["Open at", "staff", "<script", "http://", "https://"] {
        assert!(!html.contains(secret));
    }
}

#[test]
fn different_evidence_changes_the_trace_and_runtime_errors_are_not_decisions() {
    let rule = compile(include_bytes!("fixtures/programs/guards/close.stane")).unwrap();
    let input = include_str!("fixtures/programs/guards/close.txt");
    let trace = rule.trace_html("plan", Some(input.as_bytes())).unwrap();
    assert!(trace.contains("Hold / UnfinishedWork"));
    assert!(!trace.contains("Resolved"));
    let p = compile(br#"stane "next" fn bad(n: Int) -> Int { return 1 / n }"#).unwrap();
    assert!(matches!(p.trace_html("bad", Some(b"0")), Err(EvalError::Program(d)) if d.code == "ST202"));
    assert!(matches!(p.trace_html("bad", Some(b"1 + 1")), Err(EvalError::Input(_))));
}

#[test]
fn tracing_is_bounded_and_preserves_the_final_result() {
    let p = compile(br#"stane "next"
        enum Decision { Ready }
        fn f(n: Int) -> Int { return n }
        fn main(rows: List<Int>) -> Decision {
            for n in rows limit 100 { assert f(n) == n }
            return Decision.Ready
        }"#).unwrap();
    let data = format!("[{}]", vec!["42"; 100].join(","));
    let html = p.trace_html("main", Some(data.as_bytes())).unwrap();
    assert_eq!(html.matches("<li>").count(), 256);
    assert!(html.contains("<h1>Ready</h1>"));
    assert!(html.contains("first 256 events"));
}

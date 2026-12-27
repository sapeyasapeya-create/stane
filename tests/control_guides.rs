//! Keep the first commands, worked example and syntax diagram tied to the source.
use std::path::Path;
use std::process::Command;

const README: &str = include_str!("../README.md");
const GUIDE: &str = include_str!("../docs/guides/controls.md");
const INVOICE: &str = include_str!("../examples/controls/invoice.stane");
const FINANCE: &str = include_str!("../examples/controls/finance.stane");
const INPUT: &str = include_str!("../examples/controls/invoice.txt");
const FIGURE: &str = include_str!("../docs/assets/syntax.svg");

fn excerpts(text: &str) -> Vec<&str> {
    text.split("```stane\n")
        .skip(1)
        .map(|tail| tail.split_once("\n```").unwrap().0)
        .collect()
}

#[test]
fn the_introductory_commands_run_against_the_reviewed_examples() {
    let readme = README.replace("\r\n", "\n");
    let guide = GUIDE.replace("\r\n", "\n");
    let commands = readme.split_once("```text\n").unwrap().1.split_once("\n```").unwrap().0;
    let lines: Vec<_> = commands.lines().collect();
    assert_eq!(lines.len(), 2);
    for (command, expected) in lines.iter().zip([
        "Stane scenarios: 14 passed, 0 failed",
        "Decision.Reject(Reason.InvalidAmount)",
    ]) {
        assert!(guide.contains(*command));
        assert!(guide.contains(expected));
        let args = command.strip_prefix("cargo run --quiet --locked --offline -- ").unwrap();
        assert!(args.starts_with("scenario ") || args.starts_with("eval "));
        let output = Command::new(env!("CARGO_BIN_EXE_stane"))
            .args(args.split_whitespace())
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .unwrap();
        let out = String::from_utf8(output.stdout).unwrap();
        let err = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{out}\n{err}");
        assert!(out.lines().chain(err.lines()).any(|line| line == expected), "{out}\n{err}");
    }
}

#[test]
fn the_same_invoice_changes_from_rejection_to_application_or_hold() {
    let readme = README.replace("\r\n", "\n");
    let guide = GUIDE.replace("\r\n", "\n");
    let samples = excerpts(&guide);
    assert_eq!(samples.len(), 3);
    assert_eq!(excerpts(&readme), &samples[..1]);
    assert!(INVOICE.replace("\r\n", "\n").contains(samples[0]));
    for block in &samples[1..] {
        assert!(FINANCE.replace("\r\n", "\n").contains(*block));
    }

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/controls/invoice.stane");
    let program = stane::program::load(&path).unwrap();
    let matched = INPUT.replace("18451", "18450");
    let pending = matched.replace("approved: true", "approved: false");
    for (input, decision) in [
        (INPUT, "Decision.Reject(Reason.InvalidAmount)"),
        (matched.as_str(), "Decision.Apply(Operation.QueueReview)"),
        (pending.as_str(), "Decision.Hold(Reason.NeedsApproval)"),
    ] {
        let result = program.evaluate("ReviewInvoice", Some(input.as_bytes())).unwrap();
        assert_eq!(result, decision);
    }
}

#[test]
fn the_diagram_quotes_the_actual_library_and_application_by_line_number() {
    let mut seen = std::collections::BTreeSet::new();
    for row in FIGURE.lines() {
        let Some((_, tail)) = row.split_once("data-line=\"") else { continue };
        let (key, markup) = tail.split_once("\">").unwrap();
        assert!(seen.insert(key), "duplicate source line {key}");
        let (file, number) = key.rsplit_once('-').unwrap();
        let source = match file {
            "invoice" => INVOICE,
            "finance" => FINANCE,
            _ => panic!("unexpected diagram source {file}"),
        };
        let expected = source.lines().nth(number.parse::<usize>().unwrap() - 1).unwrap();
        let mut inside_tag = false;
        let mut visible = String::new();
        for ch in markup.chars() {
            match ch {
                '<' => inside_tag = true,
                '>' => inside_tag = false,
                _ if !inside_tag => visible.push(ch),
                _ => {}
            }
        }
        assert_eq!(visible, expected, "{key}");
    }
    assert_eq!(seen.len(), 30);
}

//! Braces delimit blocks in pure and managed programs. Indentation is whitespace.
use stane::program::compile;
use stane::{check_source, parse_syntax, Source};

const DECIDE: &str = r#"stane "next"
type Entry { score: Int, ready: Bool }
enum Decision { Accept, Hold, Reject }
workflow Decide(e: Entry) -> Decision {
    if not e.ready or e.score < 0 { return Decision.Reject }
    else if e.score >= 80 and e.score <= 100 { return Decision.Accept }
    else { return Decision.Hold }
}
test "boundary" {
    let sample = new Entry { score: 80, ready: true }
    assert Decide(sample) == Decision.Accept
}"#;

const MANAGED: &str = include_str!("fixtures/programs/build/module.stane");

fn rejects(source: &str) {
    let bytes = source.as_bytes();
    assert!(compile(bytes).is_err(), "compiler accepted {source}");
    assert!(check_source(bytes).is_err(), "checker accepted {source}");
    assert!(parse_syntax(bytes).is_err(), "syntax accepted {source}");
}

#[test]
fn old_header_cannot_enable_a_second_grammar() {
    rejects("stane \"next\" layout\ndef value() -> Int:\n    return 1");
    rejects("stane \"next\" layout\n# comment\ntest \"ok\":\n    assert True");
    for source in [DECIDE, MANAGED] {
        rejects(&source.replacen("stane \"next\"", "stane \"next\" layout", 1));
    }
}

#[test]
fn indentation_cannot_replace_block_delimiters_or_statement_keywords() {
    for body in [
        "def value() -> Int { return 1 }",
        "fn value() -> Int:\n    return 1",
        "fn value() -> Int { if true:\n    return 1\nreturn 0 }",
        "fn value() -> Int { var n = 1\n    n = 2\n    return n }",
        "test \"check\":\n    assert true",
        "test \"check\" { assert True }",
        "test \"check\" { assert true } # comment",
    ] {
        rejects(&format!("stane \"next\"\n{body}"));
    }
}

#[test]
fn braced_decisions_ignore_indentation_and_keep_boolean_operators() {
    for source in [
        DECIDE.to_owned(),
        DECIDE.replace("    ", "\t").replace('\n', "\r\n"),
        DECIDE.replace('\n', " "),
        DECIDE.replace("not ", "!").replace(" or ", " || ").replace(" and ", " && "),
    ] {
        let Source::Program(program) = check_source(source.as_bytes()).unwrap() else {
            panic!("expected a typed program");
        };
        for (score, ready, expected) in [
            (80, true, "Decision.Accept"),
            (79, true, "Decision.Hold"),
            (80, false, "Decision.Reject"),
            (-1, true, "Decision.Reject"),
            (101, true, "Decision.Hold"),
        ] {
            let input = format!("new Entry {{ score: {score}, ready: {ready} }}");
            assert_eq!(program.evaluate("Decide", Some(input.as_bytes())).unwrap(), expected);
        }
        assert!(program.run_tests()[0].failure.is_none());
    }
}

#[test]
fn managed_workflow_accepts_line_comments_but_requires_braces() {
    let with_comment = MANAGED.replace("policy BuildQueue", "policy BuildQueue // register");
    let Source::Program(program) = check_source(with_comment.as_bytes()).unwrap() else {
        panic!("expected a typed program");
    };
    assert!(program.workflows().any(|name| name == "Stage"));
    assert!(program.signature("Stage").is_none());
    rejects(&MANAGED.replace("-> Receipt {", "-> Receipt:"));
}

#[test]
fn double_slash_comments_leave_division_strings_and_source_positions_intact() {
    let source = r##"stane "next" // header
// The slash in the function body still means integer division.
fn half() -> Int { return 9 / 2 } // truncated
test "literal" {
    assert half() == 4
    assert "# // { }" == "# // { }"
}
test "failure" {
    assert false // reported here
}"##;
    for line_end in ["\n", "\r\n"] {
        let source = source.replace('\n', line_end);
        let program = compile(source.as_bytes()).unwrap();
        let cases = program.run_tests();
        assert!(cases[0].failure.is_none());
        let error = cases[1].failure.as_ref().unwrap();
        assert_eq!(error.code, "ST201");
        assert_eq!(error.start, source.find("assert false").unwrap());
        assert_eq!(error.line_column(source.as_bytes()), (9, 5));
    }
}

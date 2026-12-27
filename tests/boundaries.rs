//! Source and grammar boundaries. These tests deliberately stop before type checking.
use stane::{parse_syntax, Diagnostic};

const HEADER: &str = "stane \"0.1\"\n";
const AGENT: &str = concat!(
    "agent A { model local(\"a:1\") skill \"a/b\" allow { infer } ",
    "budget { calls 1 time 1s input 10 output 10 } }\n",
);
const TASK: &str = "task T(x: Text) -> Text { delegate A let y = ask(x) return y }\n";

fn program(expr: &str) -> String {
    let task = TASK.replace("ask(x)", &format!("ask({expr})"));
    format!("{HEADER}{AGENT}{task}")
}

fn valid(source: &str) {
    if let Err(d) = parse_syntax(source.as_bytes()) {
        panic!("unexpected {} at bytes {}..{}", d.code, d.start, d.end);
    }
}

fn reject(source: &[u8], code: &str) -> Diagnostic {
    let d = parse_syntax(source).expect_err("invalid source was accepted");
    assert_eq!(d.code, code, "at bytes {}..{}", d.start, d.end);
    d
}

#[test]
fn source_limit_counts_bytes_including_comments() {
    let mut source = program("x");
    source.push_str("//é");
    source.push_str(&".".repeat(65_536 - source.len()));
    valid(&source);
    source.push('.');
    reject(source.as_bytes(), "ST100");
}

#[test]
fn bad_encoding_and_forbidden_bytes_are_rejected_even_in_comments() {
    let source = program("x");
    reject(format!("\u{feff}{source}").as_bytes(), "ST100");
    for suffix in [b"//\xff".as_slice(), b"//\xc3", b"//\0", b"//\r", b"//\rx"] {
        let mut bytes = source.as_bytes().to_vec();
        bytes.extend_from_slice(suffix);
        reject(&bytes, "ST100");
    }
    valid(&format!("// first\n{source}// last").replace('\n', "\r\n"));
}

#[test]
fn spans_use_original_bytes_and_columns_count_unicode_scalars() {
    let line = "\tagent A { model local(\"é🪨\") ";
    let prefix = format!("stane \"0.1\"\r\n{line}");
    let source = format!("{prefix}£");
    let d = reject(source.as_bytes(), "ST100");
    assert_eq!((d.start, d.end), (prefix.len(), source.len()));
    assert_eq!(d.line_column(source.as_bytes()), (2, line.chars().count() + 1));
}

#[test]
fn eof_is_zero_width_and_trailing_tokens_are_not_ignored() {
    let source = program("x");
    let short = source.trim_end_matches(['}', '\n']);
    let d = reject(short.as_bytes(), "ST101");
    assert_eq!((d.start, d.end), (short.len(), short.len()));
    reject(format!("{source}{AGENT}").as_bytes(), "ST101");
    reject(b"", "ST101");
}

#[test]
fn identifiers_use_ascii_and_reserve_every_word_in_the_grammar() {
    valid(&program(&"_".repeat(64)));
    valid(&program("_x07"));
    valid(&program("Task"));
    reject(program(&"x".repeat(65)).as_bytes(), "ST100");
    reject(program("é").as_bytes(), "ST100");
    for word in include_str!("../docs/grammar/contract.ebnf").split('"').skip(1).step_by(2) {
        if word.bytes().all(|b| b.is_ascii_alphabetic()) {
            let task = TASK.replace("let y", &format!("let {word}"));
            reject(format!("{HEADER}{AGENT}{task}").as_bytes(), "ST101");
        }
    }
}

#[test]
fn numeric_tokens_require_canonical_decimal_and_a_clean_boundary() {
    for n in ["0", "4294967295"] {
        valid(&program(n).replace("time 1s", &format!("time {n}s")));
    }
    for bad in ["01", "00s", "4294967296", "4294967296s", "1_0", "1x", "1s2", "1ss"] {
        reject(program(bad).as_bytes(), "ST100");
    }
    reject(program("1s").as_bytes(), "ST101");
    reject(program("x").replace("time 1s", "time 1").as_bytes(), "ST101");
}

#[test]
fn strings_accept_only_the_five_escapes_and_keep_comment_markers() {
    valid(&program(r#""\"\\\n\t\r//é""#));
    for bad in [
        r#""\u0000""#,
        r#""\q""#,
        "\"\t\"",
        "\"\n\"",
        "\"\x7f\"",
        "\"unfinished",
    ] {
        reject(program(bad).as_bytes(), "ST100");
    }
}

#[test]
fn operators_use_longest_match_and_comparisons_do_not_chain() {
    for operator in ["<", "<=", ">", ">=", "==", "!="] {
        valid(&program(&format!("!true||x{operator}x&&false")));
    }
    for bad in ["x & x", "x | x", "x + x", "x /* comment */"] {
        reject(program(bad).as_bytes(), "ST100");
    }
    for bad in ["x < 1 < 2", "x = x", "x &&", "join()", "join(x,)", "(x,x)"] {
        reject(program(bad).as_bytes(), "ST101");
    }
}

#[test]
fn expression_depth_combines_calls_parentheses_and_negations_per_path() {
    let inner = format!("{}x", "!".repeat(10));
    let grouped = format!("{}{}{}", "(".repeat(21), inner, ")".repeat(21));
    let expr = format!("join({grouped},{grouped})");
    valid(&program(&expr));
    reject(program(&format!("!{expr}")).as_bytes(), "ST100");
    valid(&program(&format!("{}true", "false || ".repeat(1000))));
}

#[test]
fn declaration_limits_reject_the_first_excess_declaration() {
    // Repeated names are valid syntax. Name resolution is a later pass.
    let agents = AGENT.repeat(16);
    let tasks = TASK.repeat(32);
    let source = format!("{HEADER}{agents}{tasks}");
    valid(&source);
    let extra_agent = format!("{HEADER}{agents}{AGENT}{tasks}");
    let d = reject(extra_agent.as_bytes(), "ST100");
    assert_eq!(d.start, HEADER.len() + agents.len());
    let d = reject(format!("{source}{TASK}").as_bytes(), "ST100");
    assert_eq!(d.start, source.len());
    reject(format!("{HEADER}{TASK}").as_bytes(), "ST101");
    reject(format!("{HEADER}{AGENT}").as_bytes(), "ST101");
}

#[test]
fn allow_requires_a_create_path_and_deny_accepts_only_effect_kinds() {
    let source = program("x");
    let replace = |rights: &str| source.replace("allow { infer }", rights);
    valid(&replace("allow { infer, create(\"a.md\") }"));
    valid(&replace("allow { infer } deny { create }"));
    for bad in [
        "allow {}",
        "allow { infer, }",
        "allow { create }",
        "allow { infer } deny { create(\"a.md\") }",
    ] {
        reject(replace(bad).as_bytes(), "ST101");
    }
}

//! Closed set of pure calls. No host handle, dynamic dispatch or mutation.
use super::{compiler::Check, Type, Value};
use crate::Diagnostic;
use std::sync::Arc;

pub(super) fn known(name: &str) -> bool {
    matches!(
        name,
        "bytes" | "nonempty" | "contains" | "starts_with" | "trim" | "join"
            | "len" | "at" | "min" | "max" | "abs" | "parse_int" | "recover"
    )
}

pub(super) fn signature(name: &str, args: &[Type]) -> Option<Type> {
    use Type::{Bool, Int, List, Optional, Text};
    Some(match (name, args) {
        ("bytes", [Text]) | ("len", [List(_)]) => Int,
        ("nonempty", [Text]) | ("contains" | "starts_with", [Text, Text]) => Bool,
        ("trim", [Text]) | ("join", [Text, Text]) => Text,
        ("at", [List(element), Int]) => Optional(element.clone()),
        ("min" | "max", [Int, Int]) | ("abs", [Int]) => Int,
        ("parse_int", [Text]) => Optional(Arc::new(Int)),
        _ => return None,
    })
}

fn trimmed(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\r', '\n'])
}

fn optional(element: Type, value: Option<Value>) -> Value {
    let tag = if value.is_some() { "Some" } else { "None" };
    Value::Tagged(Type::Optional(Arc::new(element)), tag.into(), value.map(Arc::new))
}

fn parse_int(text: &str) -> Option<i64> {
    // Match integer literals, without accepting a leading '+' or whitespace.
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || (digits.len() > 1 && digits.starts_with('0'))
        || !digits.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    text.parse().ok()
}

pub(super) fn apply(name: &str, args: &[Value], at: usize) -> Check<Value> {
    use Value::{Bool, Int, List, Text};
    let fault = |code, message: &'static str| Diagnostic::new(code, at, at + name.len(), message);
    Ok(match (name, args) {
        ("bytes", [Text(s)]) => Int(s.len() as i64),
        ("nonempty", [Text(s)]) => Bool(!trimmed(s).is_empty()),
        ("contains", [Text(s), Text(part)]) => Bool(s.contains(part.as_str())),
        ("starts_with", [Text(s), Text(prefix)]) => Bool(s.starts_with(prefix.as_str())),
        ("trim", [Text(s)]) => Text(trimmed(s).to_owned()),
        ("join", [Text(left), Text(right)]) => {
            if left.len() + right.len() > 1024 {
                return Err(fault("ST130", "text exceeds 1,024 UTF-8 bytes"));
            }
            Text(format!("{left}{right}"))
        }
        ("len", [List(_, items)]) => Int(items.len() as i64),
        ("at", [List(element, items), Int(index)]) => {
            let value = usize::try_from(*index).ok().and_then(|i| items.get(i));
            optional(element.clone(), value.cloned())
        }
        ("min", [Int(a), Int(b)]) => Int((*a).min(*b)),
        ("max", [Int(a), Int(b)]) => Int((*a).max(*b)),
        ("abs", [Int(n)]) => Int(n.checked_abs().ok_or_else(|| fault("ST202", "integer overflow"))?),
        ("parse_int", [Text(s)]) => optional(Type::Int, parse_int(s).map(Int)),
        _ => return Err(fault("ST200", "invalid built-in call")),
    })
}

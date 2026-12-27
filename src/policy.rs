//! Compile one closed policy. Compilation reads only the supplied source bytes.
use crate::lexer::{Kind, Token};
use crate::Diagnostic;
use std::collections::{BTreeMap, BTreeSet};

const FIELDS: [&str; 4] = ["principal", "operation", "destination", "category"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Shared,
    Exclusive,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub name: String,
    pub revision: u32,
    pub read: Access,
    pub write: Access,
    prefix: String,
    digits: usize,
    allowed: BTreeMap<String, BTreeSet<String>>,
    review_limit: Option<String>,
}

impl Policy {
    /// An exact ASCII prefix and fixed number of ASCII digits, never a path.
    pub fn matches_reference(&self, id: &str) -> bool {
        id.strip_prefix(self.prefix.as_str()).is_some_and(|tail| {
            tail.len() == self.digits && tail.bytes().all(|b| b.is_ascii_digit())
        })
    }

    pub fn permits(&self, field: &str, value: &str) -> bool {
        self.allowed.get(field).is_some_and(|set| set.contains(value))
    }

    pub fn evidence_matches(&self, reviewed: &str, category: &str) -> bool {
        reviewed == category
            && self.permits("category", category)
            && self.review_limit.as_deref().is_none_or(|v| v == reviewed)
    }
}

fn error(token: Token<'_>, code: &'static str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(code, token.start, token.end, message)
}

// The lexer always appends EOF. Only matched, non-EOF terminals are consumed.
struct Cursor<'a>(&'a [Token<'a>]);

impl<'a> Cursor<'a> {
    fn current(&self) -> Token<'a> {
        self.0[0]
    }

    fn take(&mut self, text: &str) -> bool {
        if self.current().text != text {
            return false;
        }
        self.0 = &self.0[1..];
        true
    }

    fn expect(&mut self, text: &str) -> Result<(), Diagnostic> {
        if !self.take(text) {
            return Err(error(self.current(), "ST101", format!("expected {text}")));
        }
        Ok(())
    }

    fn token(&mut self, kind: Kind, expected: &str) -> Result<Token<'a>, Diagnostic> {
        let token = self.current();
        if token.kind != kind {
            return Err(error(token, "ST101", format!("expected {expected}")));
        }
        self.0 = &self.0[1..];
        Ok(token)
    }

    fn access(&mut self, read: bool) -> Result<Access, Diagnostic> {
        if self.take("deny") {
            Ok(Access::Deny)
        } else if self.take("exclusive") {
            Ok(Access::Exclusive)
        } else if read && self.take("shared") {
            Ok(Access::Shared)
        } else {
            let message = if read {
                "read must be shared, exclusive or deny"
            } else {
                "write must be exclusive or deny"
            };
            Err(error(self.current(), "ST130", message))
        }
    }

    fn reference_pattern(&mut self) -> Result<(String, usize), Diagnostic> {
        let token = self.token(Kind::Str, "a quoted reference pattern")?;
        let pattern = &token.text[1..token.text.len() - 1];
        let prefix = pattern.trim_end_matches('#');
        let digits = pattern.len() - prefix.len();
        if pattern.len() > 48
            || !(1..=16).contains(&digits)
            || !prefix.starts_with(|c: char| c.is_ascii_uppercase())
            || !prefix.bytes().all(|b| b.is_ascii_uppercase() || b == b'-')
        {
            return Err(error(
                token,
                "ST110",
                "expected an uppercase letter, uppercase letters or hyphens, then 1–16 # marks, at most 48 bytes total",
            ));
        }
        // These Windows device names remain special even with a file extension.
        if digits == 1 && matches!(prefix, "COM" | "LPT") {
            return Err(error(token, "ST110", "pattern permits reserved device names"));
        }
        Ok((prefix.to_owned(), digits))
    }

    fn literal(&mut self) -> Result<String, Diagnostic> {
        let token = self.token(Kind::Str, "a quoted policy value")?;
        // Policy alphabets exclude escapes, so valid raw and decoded values coincide.
        let value = &token.text[1..token.text.len() - 1];
        if !(1..=64).contains(&value.len())
            || !value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(error(
                token,
                "ST110",
                "expected 1–64 ASCII letters, digits or hyphens",
            ));
        }
        Ok(value.to_owned())
    }

    fn alternatives(&mut self, field: &str) -> Result<BTreeSet<String>, Diagnostic> {
        let mut values = BTreeSet::new();
        loop {
            self.expect("==")?;
            let token = self.current();
            if !values.insert(self.literal()?) {
                return Err(error(token, "ST110", "duplicate policy alternative"));
            }
            if !self.take("||") {
                return Ok(values);
            }
            self.expect(field)?;
        }
    }
}

/// Check the fixed safety clauses and compile the field and review constraints.
pub fn compile(source: &[u8]) -> Result<Policy, Diagnostic> {
    let tokens = crate::tokens(source)?;
    compile_tokens(&tokens)
}

pub(crate) fn compile_tokens(tokens: &[Token<'_>]) -> Result<Policy, Diagnostic> {
    if !matches!(tokens.last(), Some(t) if t.kind == Kind::Eof) {
        let end = tokens.last().map_or(0, |t| t.end);
        return Err(Diagnostic::new("ST101", end, end, "missing end of file"));
    }
    let mut c = Cursor(tokens);
    c.expect("stane")?;
    let edition = c.token(Kind::Str, "a quoted edition")?;
    if edition.text != "\"next\"" {
        return Err(error(edition, "ST102", "policy requires edition \"next\""));
    }
    c.expect("policy")?;
    let name = c.token(Kind::Ident, "a policy name")?.text.to_owned();
    c.expect("{")?;
    c.expect("revision")?;
    let number = c.token(Kind::Uint, "a positive policy revision")?;
    let revision = number
        .text
        .parse::<u32>()
        .ok()
        .filter(|&n| n != 0)
        .ok_or_else(|| error(number, "ST110", "revision must be a nonzero UInt"))?;
    c.expect("resource")?;
    c.expect("reference")?;
    c.expect("matches")?;
    let (prefix, digits) = c.reference_pattern()?;
    c.expect("read")?;
    let read = c.access(true)?;
    c.expect("write")?;
    let write = c.access(false)?;
    c.expect("approval")?;
    if !c.take("once") {
        return Err(error(c.current(), "ST130", "approval must be once"));
    }
    c.expect("on")?;
    c.expect("unknown")?;
    if !c.take("hold") {
        return Err(error(c.current(), "ST130", "unknown outcomes must hold"));
    }

    let mut allowed = BTreeMap::new();
    let mut has_review = false;
    let mut review_limit = None;
    while c.take("requires") {
        let field = c.current();
        if c.take("review") {
            if has_review {
                return Err(error(field, "ST110", "duplicate review rule"));
            }
            has_review = true;
            c.expect("==")?;
            c.expect("category")?;
            if c.take("&&") {
                c.expect("review")?;
                c.expect("==")?;
                review_limit = Some(c.literal()?);
            }
        } else {
            if !FIELDS.contains(&field.text) {
                return Err(error(field, "ST110", "unknown policy field"));
            }
            if allowed.contains_key(field.text) {
                return Err(error(field, "ST110", "duplicate policy field"));
            }
            c.expect(field.text)?;
            allowed.insert(field.text.to_owned(), c.alternatives(field.text)?);
        }
    }
    let close = c.current();
    c.expect("}")?;
    if c.current().kind != Kind::Eof {
        return Err(error(c.current(), "ST101", "unexpected text after policy"));
    }
    for field in FIELDS {
        if !allowed.contains_key(field) {
            return Err(error(close, "ST110", format!("missing rule for {field}")));
        }
    }
    if !has_review {
        return Err(error(close, "ST110", "missing review equality rule"));
    }
    Ok(Policy {
        name,
        revision,
        read,
        write,
        prefix,
        digits,
        allowed,
        review_limit,
    })
}

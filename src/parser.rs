//! Syntax recognition for docs/grammar/contract.ebnf. The lexer supplies a final EOF token.
use crate::{Diagnostic, Kind, Token};

type Parsed = Result<(), Diagnostic>;

pub(crate) fn parse(tokens: &[Token<'_>]) -> Result<(), Diagnostic> {
    let mut rest = tokens.iter();
    let current = rest
        .next()
        .ok_or_else(|| Diagnostic::new("ST101", 0, 0, "expected `stane`"))?;
    Parser { current, rest }.file()
}

struct Parser<'a> {
    current: &'a Token<'a>,
    rest: std::slice::Iter<'a, Token<'a>>,
}

impl Parser<'_> {
    fn error(&self, code: &'static str, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(code, self.current.start, self.current.end, message)
    }

    fn advance(&mut self) {
        if let Some(next) = self.rest.next() {
            self.current = next;
        }
    }

    fn take(&mut self, text: &str) -> bool {
        if self.current.text != text {
            return false;
        }
        self.advance();
        true
    }

    fn expect(&mut self, text: &str) -> Parsed {
        if self.take(text) {
            Ok(())
        } else {
            Err(self.error("ST101", format!("expected `{text}`")))
        }
    }

    fn expect_kind(&mut self, kind: Kind, description: &str) -> Parsed {
        if self.current.kind != kind {
            return Err(self.error("ST101", format!("expected {description}")));
        }
        self.advance();
        Ok(())
    }

    fn ident(&mut self) -> Parsed {
        self.expect_kind(Kind::Ident, "an identifier")
    }

    fn string(&mut self) -> Parsed {
        self.expect_kind(Kind::Str, "a quoted string")
    }

    fn file(&mut self) -> Parsed {
        self.expect("stane")?;
        self.string()?;
        self.declarations("agent", 16, Self::agent)?;
        self.declarations("task", 32, Self::task)?;
        if self.current.kind != Kind::Eof {
            return Err(self.error("ST101", "expected another task or end of file"));
        }
        Ok(())
    }

    fn declarations(&mut self, word: &str, limit: usize, body: fn(&mut Self) -> Parsed) -> Parsed {
        self.expect(word)?;
        body(self)?;
        let mut count = 1;
        while self.current.text == word {
            if count == limit {
                return Err(self.error("ST100", format!("at most {limit} {word}s per file")));
            }
            self.advance();
            body(self)?;
            count += 1;
        }
        Ok(())
    }

    fn agent(&mut self) -> Parsed {
        self.ident()?;
        self.expect("{")?;
        self.expect("model")?;
        self.expect("local")?;
        self.expect("(")?;
        self.string()?;
        self.expect(")")?;
        self.expect("skill")?;
        self.string()?;
        self.expect("allow")?;
        self.rights(true)?;
        if self.take("deny") {
            self.rights(false)?;
        }
        self.expect("budget")?;
        self.expect("{")?;
        self.expect("calls")?;
        self.expect_kind(Kind::Uint, "a call count")?;
        self.expect("time")?;
        self.expect_kind(Kind::Dur, "a duration in seconds")?;
        self.expect("input")?;
        self.expect_kind(Kind::Uint, "an input byte count")?;
        self.expect("output")?;
        self.expect_kind(Kind::Uint, "an output byte count")?;
        self.expect("}")?;
        self.expect("}")
    }

    // Allow lists bind each create to a path. Deny lists name only effect kinds.
    fn rights(&mut self, require_path: bool) -> Parsed {
        self.expect("{")?;
        loop {
            if self.take("create") {
                if require_path {
                    self.expect("(")?;
                    self.string()?;
                    self.expect(")")?;
                }
            } else if !self.take("infer") {
                return Err(self.error("ST101", "expected `infer` or `create`"));
            }
            if !self.take(",") {
                return self.expect("}");
            }
        }
    }

    fn task(&mut self) -> Parsed {
        self.ident()?;
        self.expect("(")?;
        self.ident()?;
        self.expect(":")?;
        self.expect("Text")?;
        self.expect(")")?;
        self.expect("->")?;
        self.expect("Text")?;
        self.expect("{")?;
        self.expect("delegate")?;
        self.ident()?;
        while self.take("requires") {
            self.expr(0)?;
        }
        loop {
            self.expect("let")?;
            self.ident()?;
            self.expect("=")?;
            self.expect("ask")?;
            self.expect("(")?;
            self.expr(0)?;
            self.expect(")")?;
            if self.current.text != "let" {
                break;
            }
        }
        while self.take("ensures") {
            self.expr(0)?;
        }
        if self.take("publish") {
            self.ident()?;
            self.expect("to")?;
            self.string()?;
        }
        self.expect("return")?;
        self.ident()?;
        self.expect("}")
    }

    fn expr(&mut self, depth: usize) -> Parsed {
        self.and_expr(depth)?;
        while self.take("||") {
            self.and_expr(depth)?;
        }
        Ok(())
    }

    fn and_expr(&mut self, depth: usize) -> Parsed {
        self.relation(depth)?;
        while self.take("&&") {
            self.relation(depth)?;
        }
        Ok(())
    }

    fn relation(&mut self, depth: usize) -> Parsed {
        self.unary(depth)?;
        if matches!(self.current.text, "==" | "!=" | "<" | "<=" | ">" | ">=") {
            self.advance();
            self.unary(depth)?;
        }
        Ok(())
    }

    // Count nesting along one expression path. Sibling arguments share a depth.
    fn unary(&mut self, depth: usize) -> Parsed {
        if matches!(self.current.kind, Kind::Str | Kind::Uint | Kind::Ident)
            || matches!(self.current.text, "true" | "false")
        {
            self.advance();
            return Ok(());
        }
        let op = self.current.text;
        if !matches!(op, "!" | "(" | "bytes" | "nonempty" | "contains" | "join") {
            return Err(self.error("ST101", "expected an expression"));
        }
        if depth == 32 {
            return Err(self.error("ST100", "expression nesting exceeds 32 levels"));
        }
        self.advance();
        match op {
            "!" => self.unary(depth + 1),
            "(" => {
                self.expr(depth + 1)?;
                self.expect(")")
            }
            _ => {
                self.expect("(")?;
                self.expr(depth + 1)?;
                while self.take(",") {
                    self.expr(depth + 1)?;
                }
                self.expect(")")
            }
        }
    }
}

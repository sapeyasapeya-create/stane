//! Compile a closed proposal/review chain. The only effect is the final managed call.
use crate::lexer::{Kind, Token};
use crate::Diagnostic;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindOfReply {
    Proposal,
    Review,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub(crate) agent: String,
    pub(crate) binding: String,
    pub(crate) kind: KindOfReply,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workflow {
    pub(crate) name: String,
    pub(crate) policy: String,
    pub(crate) tool: String,
    pub(crate) binding: String,
    pub(crate) calls: usize,
    pub(crate) input: usize,
    pub(crate) output: usize,
    pub(crate) steps: Vec<Step>,
}

impl Workflow {
    pub fn name(&self) -> &str {
        &self.name
    }
}

fn error(t: Token<'_>, code: &'static str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(code, t.start, t.end, message)
}

fn component(value: &str) -> bool {
    (1..=48).contains(&value.len())
        && value.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

struct Compiler<'a> {
    remaining: &'a [Token<'a>],
    names: BTreeSet<&'a str>,
}

impl<'a> Compiler<'a> {
    // EOF is always the final token and is never consumed.
    fn current(&self) -> Token<'a> {
        self.remaining[0]
    }

    fn take(&mut self, text: &str) -> bool {
        if self.current().text != text {
            return false;
        }
        self.remaining = &self.remaining[1..];
        true
    }

    fn expect(&mut self, words: &[&str]) -> Result<(), Diagnostic> {
        for word in words {
            if !self.take(word) {
                return Err(error(self.current(), "ST101", format!("expected {word}")));
            }
        }
        Ok(())
    }

    fn token(&mut self, kind: Kind, label: &str) -> Result<Token<'a>, Diagnostic> {
        let t = self.current();
        if t.kind != kind {
            return Err(error(t, "ST101", format!("expected {label}")));
        }
        self.remaining = &self.remaining[1..];
        Ok(t)
    }

    fn define(&mut self) -> Result<Token<'a>, Diagnostic> {
        let name = self.token(Kind::Ident, "an identifier")?;
        if !self.names.insert(name.text) {
            return Err(error(name, "ST110", "duplicate or reserved workflow name"));
        }
        Ok(name)
    }

    fn require_name(&mut self, expected: &str) -> Result<(), Diagnostic> {
        if !self.take(expected) {
            return Err(error(self.current(), "ST110", format!("expected reference to {expected}")));
        }
        Ok(())
    }

    fn binding(&mut self, managed: bool) -> Result<&'a str, Diagnostic> {
        let t = self.token(Kind::Str, "a quoted binding")?;
        let value = &t.text[1..t.text.len() - 1];
        let valid = if managed {
            value.split_once('/').is_some_and(|(a, b)| component(a) && component(b))
        } else {
            component(value)
        };
        if !valid {
            return Err(error(t, "ST110", "invalid binding component or path"));
        }
        Ok(value)
    }

    fn limit(&mut self, field: &str, max: usize) -> Result<usize, Diagnostic> {
        self.expect(&[field])?;
        let t = self.token(Kind::Uint, "a positive budget")?;
        t.text.parse().ok().filter(|n| (1..=max).contains(n))
            .ok_or_else(|| error(t, "ST130", format!("{field} must be in 1..={max}")))
    }
}

pub fn compile(source: &[u8]) -> Result<Workflow, Diagnostic> {
    compile_tokens(&crate::tokens(source)?)
}

pub(crate) fn compile_tokens(tokens: &[Token<'_>]) -> Result<Workflow, Diagnostic> {
    if !matches!(tokens.last(), Some(t) if t.kind == Kind::Eof) {
        let end = tokens.last().map_or(0, |t| t.end);
        return Err(Diagnostic::new("ST101", end, end, "missing end of file"));
    }
    let mut c = Compiler {
        remaining: tokens,
        names: BTreeSet::from([
            "workflow", "policy", "tool", "managed", "perform", "assert", "accepted",
            "Referral", "Receipt", "Proposal", "Review",
        ]),
    };
    c.expect(&["stane"])?;
    let edition = c.token(Kind::Str, "a quoted edition")?;
    if edition.text != "\"next\"" {
        return Err(error(edition, "ST102", "workflow requires edition \"next\""));
    }
    c.expect(&["workflow"])?;
    let name = c.define()?.text.to_owned();
    c.expect(&["("])?;
    let mut latest = c.define()?.text;
    c.expect(&[":", "Referral", ")", "->", "Receipt", "{", "policy"])?;
    let policy = c.define()?.text.to_owned();

    let mut agents: Vec<(Token<'_>, &str)> = Vec::new();
    while c.take("agent") {
        let agent = c.define()?;
        if agents.len() == 8 {
            return Err(error(agent, "ST130", "at most eight agents are allowed"));
        }
        c.expect(&["=", "local", "("])?;
        let token = c.current();
        let binding = c.binding(false)?;
        if agents.iter().any(|(_, other)| *other == binding) {
            return Err(error(token, "ST110", "agents must have distinct local bindings"));
        }
        agents.push((agent, binding));
        c.expect(&[")"])?;
    }
    if agents.len() < 2 {
        return Err(error(c.current(), "ST130", "at least two agents are required"));
    }
    c.expect(&["tool"])?;
    let tool = c.define()?.text.to_owned();
    c.expect(&["=", "managed", "("])?;
    let binding = c.binding(true)?.to_owned();
    c.expect(&[")", "budget", "{"])?;
    let calls = c.limit("calls", 16)?;
    let input = c.limit("input", 65_536)?;
    let output = c.limit("output", 65_536)?;
    c.expect(&["}"])?;

    // Require a single def-use chain before erasing local names from the plan.
    let mut steps: Vec<Step> = Vec::new();
    loop {
        c.expect(&["let"])?;
        let result = c.define()?.text;
        c.expect(&["="])?;
        let action = c.current();
        if c.take("perform") {
            if steps.len() < 2 {
                return Err(error(action, "ST130", "a proposal and accepted review must precede the tool"));
            }
            c.require_name(&tool)?;
            c.expect(&["("])?;
            c.require_name(latest)?;
            c.expect(&[")", "return"])?;
            c.require_name(result)?;
            c.expect(&["}"])?;
            break;
        }
        c.expect(&["ask"])?;
        // The last call is reserved for the managed tool.
        if steps.len() + 2 > calls {
            return Err(error(action, "ST130", "calls must cover all asks and the tool"));
        }
        let agent = c.token(Kind::Ident, "a declared agent")?;
        let (_, alias) = agents.iter().find(|(id, _)| id.text == agent.text)
            .ok_or_else(|| error(agent, "ST110", "undeclared agent"))?;
        if steps.last().is_some_and(|step| step.agent == agent.text) {
            return Err(error(agent, "ST130", "consecutive asks require different agents"));
        }
        c.expect(&["<"])?;
        let (kind, label) = if steps.is_empty() {
            (KindOfReply::Proposal, "Proposal")
        } else {
            (KindOfReply::Review, "Review")
        };
        if !c.take(label) {
            return Err(error(c.current(), "ST120", format!("expected reply type {label}")));
        }
        c.expect(&[">", "("])?;
        c.require_name(latest)?;
        c.expect(&[")"])?;
        if kind == KindOfReply::Review {
            c.expect(&["assert", "accepted", "("])?;
            c.require_name(result)?;
            c.expect(&[")"])?;
        }
        steps.push(Step {
            agent: agent.text.to_owned(),
            binding: (*alias).to_owned(),
            kind,
        });
        latest = result;
    }
    if c.current().kind != Kind::Eof {
        return Err(error(c.current(), "ST101", "unexpected text after workflow"));
    }
    for (agent, _) in agents {
        if !steps.iter().any(|step| step.agent == agent.text) {
            return Err(error(agent, "ST110", "unused agent"));
        }
    }
    Ok(Workflow { name, policy, tool, binding, calls, input, output, steps })
}

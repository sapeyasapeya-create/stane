//! One typed handoff chain, ending at the existing test-referral broker.
mod compiler;
mod lab;
mod local;

pub use compiler::{compile, KindOfReply, Workflow};
pub(crate) use compiler::compile_tokens;
pub use lab::{init_lab, run_lab};
pub use local::LocalAgents;

use crate::boundary::{Broker, Outcome, Reason};
use std::{fmt, io};

const TOOL: &str = "referrals/create-test";
const CALLER: &str = "client";

/// Implementations receive only the registered role, expected type and bounded message.
/// Keep them outside the trusted process if the implementation itself is untrusted.
pub trait Agents {
    fn supports(&self, binding: &str) -> bool;
    fn ask(&mut self, binding: &str, kind: KindOfReply, message: &str) -> io::Result<String>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Tool(Outcome),
    Stopped(Reason),
    Unbound,
    InvalidInput,
    AgentUnavailable,
    BadReply,
    Disagreement,
    Rejected,
    BudgetExceeded,
}

/// Only validated reply fields enter this transcript. Never copy arbitrary agent output.
#[derive(Debug)]
pub struct Turn {
    pub agent: String,
    pub reply: String,
}

#[derive(Debug)]
pub struct Report {
    pub turns: Vec<Turn>,
    pub decision: Decision,
    tool: String,
}

impl Report {
    pub fn created(&self) -> bool {
        self.decision == Decision::Tool(Outcome::Created)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for turn in &self.turns {
            writeln!(f, "{} -> {}", turn.agent, turn.reply)?;
        }
        match &self.decision {
            Decision::Tool(result) => write!(f, "{} -> {result:?}", self.tool),
            stop => write!(f, "Stopped before tool -> {stop:?}"),
        }
    }
}

struct Budget {
    calls: usize,
    input: usize,
    output: usize,
}

impl Budget {
    fn request(&mut self, size: usize) -> Result<(), Decision> {
        self.calls = self.calls.checked_sub(1).ok_or(Decision::BudgetExceeded)?;
        self.input = self.input.checked_sub(size).ok_or(Decision::BudgetExceeded)?;
        Ok(())
    }

    fn reply(&mut self, size: usize) -> Result<(), Decision> {
        self.output = self.output.checked_sub(size).ok_or(Decision::BudgetExceeded)?;
        Ok(())
    }
}

fn code(word: &str) -> bool {
    (1..=48).contains(&word.len())
        && word.bytes().all(|c| c.is_ascii_lowercase() || c == b'-')
}

fn decode<'a>(
    reply: &'a str,
    expected: KindOfReply,
    reference: &str,
    previous: Option<&str>,
) -> Result<(&'a str, bool), Decision> {
    if reply.len() > 160 {
        return Err(Decision::BadReply);
    }
    let mut parts = reply.split(' ');
    let (Some(tag), Some(id), Some(category), Some(reason), None) =
        (parts.next(), parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Decision::BadReply);
    };
    if id != reference || !code(category) || !code(reason) {
        return Err(Decision::BadReply);
    }
    if previous.is_some_and(|old| old != category) {
        return Err(Decision::Disagreement);
    }
    match (expected, tag) {
        (KindOfReply::Proposal, "PROPOSE") | (KindOfReply::Review, "ACCEPT") => Ok((category, true)),
        (KindOfReply::Review, "REJECT") => Ok((category, false)),
        _ => Err(Decision::BadReply),
    }
}

impl Workflow {
    /// Produce only the candidate argument. The broker owns all authority to dispatch.
    fn converse(
        &self,
        broker: &Broker,
        reference: &str,
        brief: &str,
        agents: &mut impl Agents,
        turns: &mut Vec<Turn>,
    ) -> Result<String, Decision> {
        if self.binding != TOOL || self.steps.iter().any(|s| !agents.supports(&s.binding)) {
            return Err(Decision::Unbound);
        }
        if brief.trim().is_empty() || brief.len() > 512 || brief.chars().any(char::is_control) {
            return Err(Decision::InvalidInput);
        }
        let mut budget = Budget { calls: self.calls, input: self.input, output: self.output };
        let mut category: Option<String> = None;
        for step in &self.steps {
            broker.revalidate().map_err(Decision::Stopped)?;
            let mut message = format!("REFERRAL {reference}\nBRIEF {brief}");
            if let Some(last) = turns.last() {
                message.push_str("\nPREVIOUS ");
                message.push_str(&last.reply);
            }
            budget.request(message.len())?;
            let reply = agents.ask(&step.binding, step.kind, &message)
                .map_err(|_| Decision::AgentUnavailable)?;
            budget.reply(reply.len())?;
            let (value, accepted) = decode(&reply, step.kind, reference, category.as_deref())?;
            category = Some(value.to_owned());
            turns.push(Turn { agent: step.agent.clone(), reply });
            if !accepted {
                return Err(Decision::Rejected);
            }
        }
        // This adapter fixes its operation and destination. Only the category is proposed.
        let category = category.ok_or(Decision::BadReply)?;
        let wire = format!("CREATE test {reference} {category}");
        budget.request(wire.len())?;
        budget.reply(b"CREATED".len())?;
        Ok(wire)
    }
}

/// Trusted host entry. The adapter implements just the bound create-test operation.
/// No agent receives this callback. A raw Broker::submit cannot spend a workflow grant.
pub fn run(
    source: &str,
    broker: Broker,
    reference: &str,
    brief: &str,
    agents: &mut impl Agents,
    dispatch: impl FnOnce(&[u8]) -> io::Result<()>,
) -> Result<Report, crate::Diagnostic> {
    let flow = compile(source.as_bytes())?;
    let mut turns = Vec::new();
    let decision = match broker.for_workflow(source, &flow.policy, reference, CALLER) {
        Err(reason) => Decision::Stopped(reason),
        Ok(bound) => match flow.converse(&bound, reference, brief, agents, &mut turns) {
            Err(stop) => stop,
            Ok(wire) => Decision::Tool(bound.submit(CALLER, wire.as_bytes(), dispatch)),
        },
    };
    Ok(Report { turns, decision, tool: flow.tool })
}

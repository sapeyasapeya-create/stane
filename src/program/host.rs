//! A file-backed, create-only outbox for typed tools. Bindings are logical names.
//! No route or user-supplied field is interpreted as a URL, path or executable.
use super::compiler::{error, Check, Cursor};
use super::*;
use crate::boundary::{tool_grant, Broker, Outcome, Reason};
use crate::{policy, MAX_SOURCE_BYTES};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::fmt;

const PRINCIPAL: &str = "client";

fn read(path: &Path) -> io::Result<String> {
    let mut body = String::new();
    File::open(path)?.take(MAX_SOURCE_BYTES as u64 + 1).read_to_string(&mut body)?;
    if body.len() > MAX_SOURCE_BYTES {
        return Err(io::Error::other("file exceeds 65,536 bytes"));
    }
    Ok(body)
}

fn checked<T>(path: &Path, source: &str, result: Check<T>) -> io::Result<T> {
    result.map_err(|d| {
        let (line, col) = d.line_column(source.as_bytes());
        io::Error::other(format!("{}:{line}:{col}: {} {}", path.display(), d.code, d.message))
    })
}

fn create(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(content)?;
    file.sync_all()
}

struct Action {
    id: String,
    wire: String,
    payload: String,
}

fn atom(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

impl Program {
    // The operator and interpreter use one canonical representation. Policy sees
    // the routing fields. The grant additionally covers every typed argument.
    fn action(&self, entry: &str, flow: &Flow, record: &Record) -> Option<Action> {
        let tool = &self.tools[&flow.tool];
        let id = record.text(&tool.key)?;
        let category = record.text(&tool.category)?;
        if record.ty != Type::Record(tool.input.clone()) || !atom(id) || !atom(category) {
            return None;
        }
        let wire = format!("{} {} {id} {category}", tool.operation, tool.destination);
        let payload = format!(
            "{entry} {} {}/{}\n{}\n",
            flow.tool, tool.destination, tool.operation, record.render()?
        );
        if payload.len() > MAX_SOURCE_BYTES {
            return None;
        }
        Some(Action { id: id.to_owned(), wire, payload })
    }

    fn approvals(&self, rules: &policy::Policy, source: &str) -> Check<Map<(Action, String)>> {
        let tokens = crate::source_tokens(source.as_bytes(), true)?;
        let mut c = Cursor(&tokens);
        let mut grants = Map::new();
        loop {
            let t = c.cur();
            c.expect("approve")?;
            let entry = c.name()?;
            let flow = self.flows.get(&entry)
                .ok_or_else(|| error(t, "ST110", "unknown approval workflow"))?;
            if c.name()? != flow.tool || flow.policy != rules.name {
                return Err(error(t, "ST110", "approval must name the workflow's tool and policy"));
            }
            let record = c.make(self, None)?.into_data()
                .ok_or_else(|| error(t, "ST120", "invalid approval literal"))?;
            let action = self.action(&entry, flow, &record)
                .ok_or_else(|| error(t, "ST120", "invalid tool argument or routing fields"))?;
            c.expect("review")?;
            let review = c.string()?;
            if !rules.matches_reference(&action.id) || !atom(&review) {
                return Err(error(t, "ST120", "invalid reference or independent review"));
            }
            if grants.insert(action.id.clone(), (action, review)).is_some() {
                return Err(error(t, "ST110", "only one grant per reference"));
            }
            if grants.len() > 128 {
                return Err(error(t, "ST130", "more than 128 grants"));
            }
            if c.end() {
                return Ok(grants);
            }
        }
    }

    fn input(&self, flow: &Flow, data: &str) -> Check<Record> {
        let tokens = crate::source_tokens(data.as_bytes(), true)?;
        let mut c = Cursor(&tokens);
        let init = c.make(self, None)?;
        if !c.end() {
            return Err(error(c.cur(), "ST101", "unexpected text after input record"));
        }
        if init.ty != Type::Record(flow.input.clone()) {
            return Err(error(tokens[0], "ST120", format!("expected input type {}", flow.input)));
        }
        init.into_data().ok_or_else(|| error(tokens[0], "ST120", "invalid input record"))
    }
}

/// Operator-only fixture setup. Never derive approval from an agent or execute a workflow here.
pub fn init_tools(module: &Path, policy: &Path, approvals: &Path, lab: &Path) -> io::Result<()> {
    let source = read(module)?;
    let p = checked(module, &source, compile(source.as_bytes()))?;
    let rules = read(policy)?;
    let plan = checked(policy, &rules, policy::compile(rules.as_bytes()))?;
    let data = read(approvals)?;
    let grants = checked(approvals, &data, p.approvals(&plan, &data))?;

    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.create(lab)?;
    let controls = lab.join("controls");
    let state = lab.join("state");
    let outbox = lab.join("outbox");
    for path in [&controls, &state, &outbox] {
        fs::create_dir(path)?;
    }
    create(&controls.join("policy.stane"), rules.as_bytes())?;
    create(&state.join("events"), b"")?;
    create(&outbox.join("attempts"), b"")?;
    for (id, (action, review)) in grants {
        let grant = tool_grant(
            plan.revision, PRINCIPAL, &action.wire, &rules, &source, &action.payload,
        );
        create(&controls.join(format!("{id}.grant")), grant.as_bytes())?;
        create(&controls.join(format!("{id}.review")), review.as_bytes())?;
    }
    // Publish the source last. Partial provisioning cannot start a workflow.
    create(&controls.join("workflow.stane"), source.as_bytes())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Tool(Outcome),
    Stopped(Reason),
    AssertionFailed { line: usize },
    ToolRequirementFailed,
    KeyChanged,
    BudgetExceeded,
    InvalidValue,
}

#[derive(Debug)]
pub struct Report {
    pub turns: Vec<String>,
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
            writeln!(f, "{turn}")?;
        }
        match &self.decision {
            Decision::Tool(outcome) => write!(f, "{} -> {outcome:?}", self.tool),
            stop => write!(f, "Stopped before tool -> {stop:?}"),
        }
    }
}

fn charge(remaining: &mut usize, bytes: usize) -> Result<(), Decision> {
    *remaining = remaining.checked_sub(bytes).ok_or(Decision::BudgetExceeded)?;
    Ok(())
}

fn enqueue(outbox: &Path, action: &Action) -> io::Result<()> {
    let mut attempts = OpenOptions::new().append(true).open(outbox.join("attempts"))?;
    writeln!(attempts, "{}", action.id)?;
    attempts.sync_all()?;
    // The broker validated the key against its resource pattern before this callback.
    create(&outbox.join(&action.id), action.payload.as_bytes())
}

struct Run<'a> {
    source: &'a str,
    program: &'a Program,
    lab: &'a Path,
    entry: &'a str,
    flow: &'a Flow,
}

impl Run<'_> {
    fn execute(&self, input: Record, turns: &mut Vec<String>) -> Result<Outcome, Decision> {
        let flow = self.flow;
        let tool = &self.program.tools[&flow.tool];
        let id = input.text(&tool.key).ok_or(Decision::InvalidValue)?.to_owned();
        let broker = Broker::new(self.lab.join("controls"), self.lab.join("state"))
            .for_workflow(self.source, &flow.policy, &id, PRINCIPAL)
            .map_err(Decision::Stopped)?;
        let mut engine = Engine::new(self.program);
        let mut env = Values::from([(flow.param.clone(), Value::Record(Arc::new(input)))]);
        let (mut incoming, mut outgoing) = (flow.input_budget, flow.output_budget);

        for step in &flow.steps {
            match step {
                Step::Assert(test, offset) => {
                    if !engine.truth(test, &env).map_err(|_| Decision::InvalidValue)? {
                        let line = self.source[..*offset].bytes().filter(|b| *b == b'\n').count() + 1;
                        return Err(Decision::AssertionFailed { line });
                    }
                }
                Step::Bind(name, expr) => {
                    let value = engine.eval(expr, &env).map_err(|_| Decision::InvalidValue)?;
                    env.insert(name.clone(), value);
                }
                Step::Ask { result, role, argument } => {
                    broker.revalidate().map_err(Decision::Stopped)?;
                    let agent = &self.program.agents[role];
                    let message = &env[argument];
                    charge(&mut incoming, message.render().ok_or(Decision::BudgetExceeded)?.len())?;
                    // A new local environment contains only this agent's declared input.
                    let local = Values::from([(agent.param.clone(), message.clone())]);
                    let reply = engine.make(&agent.result, &local).map_err(|_| Decision::InvalidValue)?;
                    let rendered = reply.render().ok_or(Decision::BudgetExceeded)?;
                    charge(&mut outgoing, rendered.len())?;
                    turns.push(format!("{role} -> {rendered}"));
                    env.insert(result.clone(), Value::Record(Arc::new(reply)));
                }
            }
        }

        let Some(Value::Record(argument)) = env.remove(&flow.argument) else {
            return Err(Decision::InvalidValue);
        };
        let action = self.program.action(self.entry, flow, &argument).ok_or(Decision::InvalidValue)?;
        if action.id != id {
            return Err(Decision::KeyChanged);
        }
        let params = Values::from([(tool.param.clone(), Value::Record(argument))]);
        if !tool.guards.iter().all(|guard| matches!(engine.truth(guard, &params), Ok(true))) {
            return Err(Decision::ToolRequirementFailed);
        }
        charge(&mut incoming, action.payload.len())?;
        charge(&mut outgoing, b"CREATED".len())?;
        let broker = broker.with_payload(&action.payload).map_err(Decision::Stopped)?;
        Ok(broker.submit(PRINCIPAL, action.wire.as_bytes(), |_| {
            enqueue(&self.lab.join("outbox"), &action)
        }))
    }
}

/// Run one named workflow from checked, caller-supplied source against a provisioned lab.
pub fn run(module: &Path, lab: &Path, entry: &str, input: &Path) -> io::Result<Report> {
    let source = read(module)?;
    let program = checked(module, &source, compile(source.as_bytes()))?;
    let flow = program.flows.get(entry).ok_or_else(|| io::Error::other("unknown workflow"))?;
    let data = read(input)?;
    let item = checked(input, &data, program.input(flow, &data))?;
    let mut turns = Vec::new();
    let run = Run { source: &source, program: &program, lab, entry, flow };
    let decision = match run.execute(item, &mut turns) {
        Ok(outcome) => Decision::Tool(outcome),
        Err(stop) => stop,
    };
    Ok(Report { turns, decision, tool: flow.tool.clone() })
}

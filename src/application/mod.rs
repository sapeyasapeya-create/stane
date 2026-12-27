//! Statically link a typed task to a checked guard. There is no writer,
//! principal, fact provider, or credential in an application source file.
mod check;
mod scenarios;

use super::{modules, tasks, Data, Guard, Program, Schema, Type};
use crate::Diagnostic;
use std::path::Path;
pub use scenarios::Observation;

#[derive(Debug)]
pub struct Application {
    plan: check::Plan,
    task: tasks::Task,
    policy: Program,
    archive: Vec<u8>,
    tests: Vec<scenarios::Case>,
}

pub fn is_entry(bytes: &[u8]) -> bool {
    crate::source_tokens(bytes, true).is_ok_and(|t| t.get(2).is_some_and(|v| v.text == "application"))
}

// The plan parser must see a complete entry and no trailing operations.
// Native scenarios, if present, occur only after the outer closing brace.
fn split(source: &[u8]) -> Result<(check::Plan, usize), Diagnostic> {
    let tokens = crate::source_tokens(source, true)?;
    let mut depth = 0usize;
    let mut end = source.len();
    for t in tokens {
        match t.text {
            "{" => depth += 1,
            "}" if depth > 0 => {
                depth -= 1;
                if depth == 0 { end = t.end; break; }
            }
            _ => {}
        }
    }
    Ok((check::parse(&source[..end])?, end))
}

pub(crate) fn check_entry(bytes: &[u8]) -> Result<(), Diagnostic> {
    split(bytes).map(|_| ())
}

fn locate(path: &Path, source: &[u8], d: Diagnostic) -> String {
    let (line, col) = d.line_column(source);
    format!("{}:{line}:{col}: {} {}", path.display(), d.code, d.message)
}

fn args_shape(schema: &Schema, expected: &Schema) -> bool {
    matches!((schema, expected),
        (Schema::Record { name, fields }, Schema::Record { fields: required, .. })
        if name.rsplit("::").next() == Some("Args") && fields == required)
}

/// Each referenced file is a sibling entry with its own dependency graph.
/// Preserve the exact guard bytes for comparison with an installed policy.
pub fn load(path: &Path) -> Result<Application, String> {
    let source = modules::regular(path, crate::MAX_SOURCE_BYTES)?;
    load_buffer(path, &source)
}

/// Check an unsaved entry against its saved sibling task, guard and locks.
pub fn load_buffer(path: &Path, source: &[u8]) -> Result<Application, String> {
    let diagnostic = |d| locate(path, source, d);
    let (plan, end) = split(source).map_err(&diagnostic)?;
    let task = tasks::load(&path.with_file_name(&plan.task_file))?;
    let archive = modules::archive(&path.with_file_name(&plan.guard_file))?;
    let policy = modules::compile_archive(&archive)?;
    let guard = policy.guard().ok_or("ST406 expected an application guard")?;
    if task.name() != plan.task || guard.name != plan.guard || guard.operation != plan.operation {
        return Err("ST406 task, guard or allowed operation does not match its declaration".into());
    }
    if guard.screening.is_some() || policy.sensitive_fields().next().is_some() {
        return Err("ST190 use the dedicated single-check writer for a sensitive guard".into());
    }
    let args = policy.schema(&Type::Record("Args".into()));
    let output = task.output_schema();
    let mut stops = Vec::new();
    let valid = match &output {
        Schema::Tagged { name, variants } if name == "Result" => {
            match (variants.get("Ok"), variants.get("Err")) {
                (Some(Some(ok)), Some(Some(Schema::Enum { variants, .. }))) => {
                    stops = variants.clone();
                    args_shape(ok, &args)
                }
                _ => false,
            }
        }
        direct => args_shape(direct, &args),
    };
    if !valid {
        return Err("ST120 task must produce matching Args or Result<Args, unit enum>".into());
    }
    plan.check_fields(|key| policy.types["Args"].get(key) == Some(&Type::Bool))
        .map_err(&diagnostic)?;
    let tests = scenarios::parse(source, end, &policy, &stops).map_err(diagnostic)?;
    if !tests.is_empty() && !task.has_mock() {
        return Err("ST330 application scenarios require a recorded task mock".into());
    }
    Ok(Application { plan, task, policy, archive, tests })
}

impl Application {
    pub fn name(&self) -> &str { &self.plan.name }
    pub fn guard(&self) -> &Guard { self.policy.guard().expect("checked guard") }
    pub fn guard_archive(&self) -> &[u8] { &self.archive }
    pub fn task(&self) -> &tasks::Task { &self.task }

    /// Run with a host-selected adapter. Check revocation before and after
    /// each call. On an interrupted call the host must reconcile its attempt.
    pub fn propose(&self, input: &[u8], adapter: &mut (impl tasks::Adapter + ?Sized),
                   current: impl Fn() -> bool) -> Result<Proposal<'_>, String> {
        let mut owner = self.task.input_owner();
        owner.set(input)?;
        let result = owner.run_checked(adapter, current);
        if owner.unresolved() { return Err("ST330 unresolved agent call, reconcile before retry".into()); }
        self.bind(&result?)
    }

    pub fn propose_mock(&self) -> Result<Proposal<'_>, String> {
        self.bind(&self.task.run_mock()?)
    }

    fn bind(&self, output: &str) -> Result<Proposal<'_>, String> {
        let value = match self.task.result_data(output)? {
            Data::Tagged(tag, Some(payload)) if tag == "Ok" => Ok(*payload),
            Data::Tagged(tag, Some(payload)) if tag == "Err" => {
                let Data::Variant(stop) = *payload else { return Err("ST320 bad stop reason".into()) };
                Err(stop)
            }
            data @ Data::Record(_) => Ok(data),
            _ => return Err("ST320 bad task result".into()),
        };
        Ok(Proposal { app: self, value })
    }
}

/// This data has no authority. The trusted host supplies evidence separately.
pub struct Proposal<'a> {
    app: &'a Application,
    value: Result<Data, String>,
}

#[must_use = "a planned action still requires the independent writer"]
pub enum Outcome<'a> {
    Apply(Permit<'a>),
    Hold(String),
    Reject(String),
    Stopped(String),
    Cancelled,
}

/// A one-use instruction to the host, never a destination credential.
/// Private fields and a consuming callback prevent changing the arguments
/// between evaluation and dispatch. Only a writer can commit a real effect.
#[must_use]
pub struct Permit<'a> {
    guard: &'a Guard,
    args: Data,
}

impl Permit<'_> {
    pub fn perform<T>(self, write: impl FnOnce(&Guard, Data) -> T) -> T {
        write(self.guard, self.args)
    }
}

impl<'a> Proposal<'a> {
    pub fn args(&self) -> Option<&Data> { self.value.as_ref().ok() }

    pub fn evaluate(self, facts: Data, approved: bool) -> Result<Outcome<'a>, String> {
        let args = match self.value {
            Ok(args) => args,
            Err(reason) => return Ok(Outcome::Stopped(reason)),
        };
        let input = Data::Record([
            ("args".into(), args.clone()), ("facts".into(), facts),
            ("approved".into(), Data::Bool(approved)),
        ].into());
        let guard = self.app.guard();
        let result = self.app.policy.evaluate_data(&guard.name, input)
            .map_err(|_| "ST407 invalid evidence or failed guard evaluation")?;
        let Data::Tagged(kind, Some(payload)) = result else { return Err("ST407 invalid decision".into()) };
        let Data::Variant(case) = *payload else { return Err("ST407 invalid case".into()) };
        match kind.as_str() {
            "Reject" => Ok(Outcome::Reject(case)),
            "Hold" => Ok(Outcome::Hold(case)),
            "Apply" if case == guard.operation => {
                let perform = self.app.plan.should_perform(|key| {
                    let Data::Record(fields) = &args else { return None };
                    match fields.get(key)? { Data::Bool(flag) => Some(*flag), _ => None }
                }).ok_or("ST407 invalid action condition")?;
                if !perform { return Ok(Outcome::Cancelled); }
                if !approved { return Ok(Outcome::Hold("ApprovalMissing".into())); }
                Ok(Outcome::Apply(Permit { guard, args }))
            }
            _ => Err("ST407 invalid operation".into()),
        }
    }
}

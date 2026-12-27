//! Native application tests have a recorded agent transcript and explicit
//! synthetic evidence. No executable host or alternate destination is accepted.
use super::{Application, Outcome};
use super::super::{compiler::{error, Check, Cursor}, typed, BTreeSet, Data, Program, Type};

#[derive(Debug)]
pub(super) struct Case {
    name: String,
    facts: Data,
    approved: bool,
    expected: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Observation {
    pub name: String,
    pub expected: String,
    pub actual: Result<String, String>,
}

pub(super) fn parse(source: &[u8], start: usize, p: &Program, stops: &[String]) -> Check<Vec<Case>> {
    let tokens = crate::source_tokens(source, true)?;
    let mut c = Cursor(&tokens[tokens.partition_point(|t| t.start < start)..]);
    let mut tests = Vec::new();
    let mut names = BTreeSet::new();
    while !c.end() {
        let site = c.cur();
        c.expect("scenario")?;
        let name = c.string()?;
        if tests.len() == 128 || name.trim().is_empty() || name.len() > 160
            || name.chars().any(char::is_control) || !names.insert(name.clone()) {
            return Err(error(site, "ST110", "expected up to 128 distinct single-line scenarios"));
        }
        c.expect("{")?;
        c.expect("facts")?;
        let record = c.data(p, &Type::Record("Facts".into()))?;
        let facts = typed::export_data(p, &record)?;
        c.expect("approved")?;
        let approved = c.take("true");
        if !approved { c.expect("false")?; }
        c.expect("expect")?;
        let expected = if c.take("Cancelled") {
            "Cancelled".to_owned()
        } else {
            let at = c.cur();
            let kind = c.name()?;
            c.expect("(")?;
            let label = c.case_name()?;
            c.expect(")")?;
            let valid = match kind.as_str() {
                "Apply" => p.guard().is_some_and(|g| g.operation == label),
                "Hold" if label == "ApprovalMissing" => true,
                "Hold" | "Reject" => p.enums["Reason"].contains(&label),
                "Stopped" => stops.contains(&label),
                _ => false,
            };
            if !valid { return Err(error(at, "ST120", "unknown application outcome")); }
            format!("{kind}({label})")
        };
        c.expect("}")?;
        tests.push(Case { name, facts, approved, expected });
    }
    Ok(tests)
}

impl Application {
    pub fn scenario_count(&self) -> usize { self.tests.len() }

    /// Execute the recorded task at most once per suite. Use the exact
    /// frozen result in every comparison, without exposing the proposal.
    pub fn scenarios(&self) -> Vec<Observation> {
        if self.tests.is_empty() { return Vec::new(); }
        let mock = self.task.run_mock();
        self.tests.iter().map(|test| {
            let actual = mock.as_ref().map_err(Clone::clone)
                .and_then(|output| self.bind(output))
                .and_then(|proposal| proposal.evaluate(test.facts.clone(), test.approved))
                .map(|outcome| match outcome {
                    Outcome::Apply(permit) => permit.perform(|guard, _| format!("Apply({})", guard.operation)),
                    Outcome::Hold(reason) => format!("Hold({reason})"),
                    Outcome::Reject(reason) => format!("Reject({reason})"),
                    Outcome::Stopped(reason) => format!("Stopped({reason})"),
                    Outcome::Cancelled => "Cancelled".into(),
                });
            Observation { name: test.name.clone(), expected: test.expected.clone(), actual }
        }).collect()
    }
}

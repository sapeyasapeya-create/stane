//! Explicitly provision a synthetic, persistent test directory. Never provision from run_lab.
use super::{Agents, Report, CALLER, TOOL};
use crate::boundary::{workflow_grant, Broker};
use crate::{policy, Diagnostic, MAX_SOURCE_BYTES};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

fn source(path: &Path) -> io::Result<String> {
    let mut body = String::new();
    File::open(path)?.take(MAX_SOURCE_BYTES as u64 + 1).read_to_string(&mut body)?;
    if body.len() > MAX_SOURCE_BYTES {
        return Err(io::Error::other("source exceeds 65,536 bytes"));
    }
    Ok(body)
}

fn diagnostic(file: &Path, source: &str, err: Diagnostic) -> io::Error {
    let (line, col) = err.line_column(source.as_bytes());
    io::Error::other(format!("{}:{line}:{col}: {} {}", file.display(), err.code, err.message))
}

fn create(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut out = File::create_new(file)?;
    out.write_all(bytes)?;
    out.sync_all()
}

/// Synthetic operator setup. The two decisions and reviewed facts are fixed by this fixture.
pub fn init_lab(workflow: &Path, rules: &Path, lab: &Path) -> io::Result<()> {
    let text = source(workflow)?;
    let flow = super::compile(text.as_bytes()).map_err(|d| diagnostic(workflow, &text, d))?;
    let policy = source(rules)?;
    let plan = policy::compile(policy.as_bytes()).map_err(|d| diagnostic(rules, &policy, d))?;
    if plan.name != flow.policy || flow.binding != TOOL {
        return Err(io::Error::other("workflow must name the supplied policy and supported tool"));
    }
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
    create(&controls.join("policy.stane"), policy.as_bytes())?;
    create(&controls.join("workflow.stane"), text.as_bytes())?;
    create(&state.join("events"), b"")?;
    create(&outbox.join("attempts"), b"")?;
    for (id, category) in [("DEMO-0042", "housing"), ("DEMO-0043", "benefits")] {
        let wire = format!("CREATE test {id} {category}");
        let grant = workflow_grant(plan.revision, CALLER, &wire, &policy, &text);
        create(&controls.join(format!("{id}.grant")), grant.as_bytes())?;
        create(&controls.join(format!("{id}.review")), category.as_bytes())?;
    }
    Ok(())
}

/// Local create-only tool. Count every attempt independently of the broker's response.
fn create_test(outbox: &Path, request: &[u8]) -> io::Result<()> {
    let mut attempts = fs::OpenOptions::new().append(true).open(outbox.join("attempts"))?;
    attempts.write_all(b"CREATE\n")?;
    attempts.sync_all()?;
    let id = match request {
        b"CREATE test DEMO-0042 housing" => "DEMO-0042",
        b"CREATE test DEMO-0043 benefits" => "DEMO-0043",
        _ => return Err(io::Error::other("destination refused request")),
    };
    create(&outbox.join(id), request)
}

pub fn run_lab(
    workflow: &Path,
    lab: &Path,
    reference: &str,
    brief: &str,
    agents: &mut impl Agents,
) -> io::Result<Report> {
    let text = source(workflow)?;
    let broker = Broker::new(lab.join("controls"), lab.join("state"));
    super::run(&text, broker, reference, brief, agents, |wire| {
        create_test(&lab.join("outbox"), wire)
    }).map_err(|d| diagnostic(workflow, &text, d))
}

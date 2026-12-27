//! Local, synthetic QueueReview profile. Trusted operators publish two
//! independent snapshots. Only the host may create attempt markers. Neither
//! file nor the task result confers permission to write to a destination.
use super::{Adapter, Task, Type, Value};
use crate::program::Data;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const CLOSED: &str = "ST331 review authority unavailable, changed or expired";
const MISMATCH: &str = "ST320 proposed review differs from approved arguments";

fn now() -> Option<u64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn snapshot(dir: &Path, name: &str) -> Option<String> {
    let path = dir.join(name);
    if !fs::symlink_metadata(&path).ok()?.is_file() { return None; }
    let mut text = String::new();
    File::open(path).ok()?.take(crate::MAX_SOURCE_BYTES as u64 + 1)
        .read_to_string(&mut text).ok()?;
    (text.len() <= crate::MAX_SOURCE_BYTES && text.is_ascii()).then_some(text)
}

fn id(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn number(s: &str) -> Option<i64> {
    let n = s.parse::<i64>().ok()?;
    (n > 0 && n.to_string() == s).then_some(n)
}

// Resolve every name in the register, including canonical names. A duplicate
// anywhere invalidates the snapshot. Never use a caller-supplied alias as a path.
fn resolve<'a>(text: &'a str, alias: &str, version: i64, amount: i64) -> Option<(&'a str, i64)> {
    let mut lines = text.lines();
    let revision = number(lines.next()?.strip_prefix("revision ")?)?;
    let mut names = BTreeSet::new();
    let mut selected = None;
    for row in lines {
        let mut fields = row.split_ascii_whitespace();
        let target = fields.next()?;
        let actual = number(fields.next()?)?;
        let pence = number(fields.next()?)?;
        for name in std::iter::once(target).chain(fields) {
            if !id(name) || !names.insert(name) { return None; }
            if name == alias && actual == version && pence == amount {
                selected = Some((target, revision));
            }
        }
    }
    selected
}

/// A pinned resource and independent, time-limited consent for one exact quote.
/// Trust the directory, its publishers, the local clock and the host's choice
/// of compiled program. Keep the agent outside this directory.
pub struct Review {
    directory: PathBuf,
    register: String,
    approval: String,
    target: String,
    version: i64,
    proposed_pence: i64,
    opened: u64,
    expires: u64,
}

impl Review {
    /// The register lists canonical resources and aliases. Approval must bind
    /// the exact canonical target, register revision, version and amount.
    pub fn open(dir: &Path, alias: &str, version: i64, proposed_pence: i64) -> Result<Self, String> {
        let directory = dir.canonicalize().map_err(|_| CLOSED)?;
        let register = snapshot(&directory, "register").ok_or(CLOSED)?;
        let approval = snapshot(&directory, "approval").ok_or(CLOSED)?;
        let (target, revision) = resolve(&register, alias, version, proposed_pence).ok_or(CLOSED)?;
        let fields: Vec<_> = approval.split_ascii_whitespace().collect();
        let ["approve", epoch, source, "ReviewQuote", "QueueReview", canonical, v, p, expiry] =
            fields.as_slice() else { return Err(CLOSED.into()); };
        if number(epoch).is_none() || number(source) != Some(revision) || *canonical != target
            || number(v) != Some(version) || number(p) != Some(proposed_pence)
        {
            return Err(CLOSED.into());
        }
        let expires = number(expiry).ok_or(CLOSED)? as u64;
        let review = Self {
            target: target.into(), directory, register, approval, version, proposed_pence,
            opened: now().ok_or(CLOSED)?, expires,
        };
        review.verify()?;
        Ok(review)
    }

    fn verify(&self) -> Result<(), String> {
        if snapshot(&self.directory, "register").as_ref() != Some(&self.register)
            || snapshot(&self.directory, "approval").as_ref() != Some(&self.approval)
            || !now().is_some_and(|time| self.opened <= time && time < self.expires)
        {
            return Err(CLOSED.into());
        }
        Ok(())
    }

    // A crash, a lost reply or a revoked grant must never release this slot.
    // The marker has no body. Its key is independent of alias and approval ID.
    fn claim(&self) -> Result<(), String> {
        let attempts = self.directory.join("attempts");
        if !fs::symlink_metadata(&attempts).is_ok_and(|m| m.is_dir()) {
            return Err(CLOSED.into());
        }
        let path = attempts.join(format!("quote-{}.{}", self.target, self.version));
        let marker = OpenOptions::new().create_new(true).write(true).open(path)
            .map_err(|err| if err.kind() == std::io::ErrorKind::AlreadyExists {
                "ST332 resource version already attempted"
            } else { CLOSED })?;
        marker.sync_all().map_err(|_| CLOSED)?;
        #[cfg(unix)]
        File::open(attempts).and_then(|dir| dir.sync_all()).map_err(|_| CLOSED)?;
        Ok(())
    }

    /// Admit one process for this target and version. The private owner is
    /// populated from the approved tuple. A recommendation must echo it exactly.
    /// A hold yields no proposal. Every admitted outcome keeps its attempt slot.
    pub fn run(&self, task: &Task, adapter: &mut (impl Adapter + ?Sized))
        -> Result<Option<Proposal<'_>>, String>
    {
        if task.name() != "ReviewQuote" || task.root.input != Type::Record("Quote".into())
            || task.root.output != Type::Enum("Decision".into())
        {
            return Err("ST300 expected ReviewQuote(Quote) -> Decision".into());
        }
        let input = format!(
            "new Quote {{ target: \"{}\", version: {}, proposedPence: {} }}",
            self.target, self.version, self.proposed_pence
        );
        let mut owner = task.input_owner();
        owner.set(input.as_bytes())?;
        self.verify()?;
        self.claim()?;
        let result = owner.run_checked(adapter, || self.verify().is_ok())?;
        let decision = task.decode(result.as_bytes(), &task.root.output).map_err(|_| MISMATCH)?;
        match decision {
            Value::Variant(_, tag) if tag == "Hold" => Ok(None),
            Value::Tagged(_, tag, Some(quote)) if tag == "Review" => {
                let expected = task.decode(input.as_bytes(), &task.root.input).map_err(|_| MISMATCH)?;
                if quote.as_ref() != &expected { return Err(MISMATCH.into()); }
                self.verify()?;
                Ok(Some(Proposal(self)))
            }
            _ => Err(MISMATCH.into()),
        }
    }
}

/// A checked recommendation. The writer must separately verify the caller,
/// grant, register, expiry and one-time effect at the commit point.
pub struct Proposal<'a>(&'a Review);

impl Proposal<'_> {
    /// Derive the canonical target, version and exact Args fields together.
    /// No new values can be supplied by the model at this handoff.
    pub fn guard_input(&self) -> Result<(&str, i64, Data), String> {
        let review = self.0;
        review.verify()?;
        let args = Data::Record(BTreeMap::from([
            ("proposedPence".into(), Data::Int(review.proposed_pence)),
        ]));
        Ok((&review.target, review.version, args))
    }
}

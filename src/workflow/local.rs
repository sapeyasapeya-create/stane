//! Two deterministic, offline agents for the synthetic inbox.
use super::{Agents, KindOfReply};
use std::io;

pub struct LocalAgents;

fn has(brief: &str, terms: &[&str]) -> bool {
    brief.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| terms.iter().any(|term| term.eq_ignore_ascii_case(word)))
}

impl Agents for LocalAgents {
    fn supports(&self, binding: &str) -> bool {
        matches!(binding, "intake" | "checker")
    }

    fn ask(&mut self, binding: &str, kind: KindOfReply, message: &str) -> io::Result<String> {
        let invalid = || io::Error::other("invalid handoff");
        let mut lines = message.lines();
        let id = lines.next().and_then(|s| s.strip_prefix("REFERRAL ")).ok_or_else(invalid)?;
        let brief = lines.next().and_then(|s| s.strip_prefix("BRIEF ")).ok_or_else(invalid)?;
        let housing = has(brief, &["rent", "housing", "tenancy"]);
        let benefits = has(brief, &["benefits", "pension", "allowance"]);
        if kind == KindOfReply::Proposal {
            if binding != "intake" || lines.next().is_some() {
                return Err(invalid());
            }
            let suggestion = if housing {
                "housing shelter"
            } else if benefits {
                "benefits support"
            } else {
                "unknown unclear"
            };
            return Ok(format!("PROPOSE {id} {suggestion}"));
        }
        let previous = lines.next().and_then(|s| s.strip_prefix("PREVIOUS ")).ok_or_else(invalid)?;
        let category = previous.split(' ').nth(2).ok_or_else(invalid)?;
        // Checker refuses mixed, negated and vague requests even if Intake picked a label.
        let consistent = matches!((housing, benefits, category),
            (true, false, "housing") | (false, true, "benefits"));
        let vote = match binding {
            "checker" if !consistent || has(brief, &["not", "cancel", "withdraw"]) => "REJECT",
            "checker" => "ACCEPT",
            "intake" if consistent && previous.starts_with("ACCEPT ") => "ACCEPT",
            "intake" => "REJECT",
            _ => return Err(invalid()),
        };
        let reason = match (vote, binding) {
            ("REJECT", _) => "needs-review",
            (_, "checker") => "consistent",
            _ => "confirmed",
        };
        Ok(format!("{vote} {id} {category} {reason}"))
    }
}

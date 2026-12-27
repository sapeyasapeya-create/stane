//! M30. Check typed handoffs and the exact recipients of each branch.
use stane::program::Schema;
use stane::tasks::{compile, Adapter, Request};
use std::io::{self, Write};

const REVIEW: &str = r#"stane "next"
enum Stop { InvalidAmount, MissingEvidence }
fn positive(n: Int) -> Bool { return n is above 0 }
fn propose(n: Int) -> Result<Int, Stop> { return Ok(n) }
fn hold(n: Int) -> Result<Int, Stop> { return Err(Stop.InvalidAmount) }
fn decline(s: Stop) -> Result<Int, Stop> { return Err(s) }

agent Reader(Text) -> Int
agent Checker(Int) -> Result<Int, Stop>
task Review(document: Text) -> Result<Int, Stop> {
    allow { Reader.ask, Checker.ask }
    budget { calls 2 input 128 output 128 }
    let amount = ask Reader<Int>(document)
    if positive(amount) {
        let verified = ask Checker<Result<Int, Stop>>(amount)
        match verified {
            Ok(value) => { return propose(value) }
            Err(reason) => { return decline(reason) }
        }
    } else {
        return hold(amount)
    }
}
mock Review("quote") { Reader => 18450, Checker => Ok(18450) }
"#;

struct Host<'a> {
    missing: Option<&'a str>,
    calls: Vec<(String, String)>,
    replies: &'a [&'a str],
}

impl<'a> Host<'a> {
    fn new(replies: &'a [&'a str]) -> Self {
        Self { missing: None, calls: vec![], replies }
    }
}

impl Adapter for Host<'_> {
    fn supports(&self, agent: &str, _: &Schema, _: &Schema) -> bool {
        self.missing != Some(agent)
    }
    fn ask(&mut self, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()> {
        self.calls.push((request.agent.to_owned(), request.input.to_owned()));
        let text = self.replies.get(self.calls.len() - 1).expect("unexpected extra dispatch");
        reply.write_all(text.as_bytes())
    }
}

fn playback(source: &str) -> String {
    compile(source.as_bytes()).unwrap().run_mock().unwrap()
}

#[test]
fn negative_amount_returns_a_typed_stop_without_contacting_the_checker() {
    let task = compile(REVIEW.as_bytes()).unwrap();
    assert_eq!(task.run_mock().unwrap(), "Ok(18450)");
    assert_eq!(task.call_count(), 2);
    let mut host = Host::new(&["0"]);
    let input = br#""quote""#;
    assert_eq!(task.run(input, &mut host).unwrap(), "Err(Stop.InvalidAmount)");
    assert_eq!(host.calls, [("Reader".into(), "\"quote\"".into())]);
    let mut host = Host::new(&["24", "Err(Stop.MissingEvidence)"]);
    assert_eq!(task.run(input, &mut host).unwrap(), "Err(Stop.MissingEvidence)");
    assert_eq!(host.calls[1], ("Checker".into(), "24".into()));
    let mut host = Host::new(&["10", "Err(Stop.InvalidInput)"]);
    assert!(task.run(input, &mut host).unwrap_err().starts_with("ST320"));
    // Preflight includes agents that may be skipped by an early return.
    let mut host = Host::new(&[]);
    host.missing = Some("Checker");
    assert!(task.run(input, &mut host).unwrap_err().starts_with("ST330"));
    assert!(host.calls.is_empty());
}

#[test]
fn compiler_rejects_bad_paths_even_when_the_fixture_skips_them() {
    for (before, after) in [
        ("calls 2", "calls 1"),
        ("Checker.ask", "Checker.delegate"),
        ("Reader.ask, Checker.ask", "Reader.ask"),
        ("positive(amount)", "propose(amount)"),
        ("positive(amount)", "positive(document)"),
        ("match verified", "match amount"),
        ("Ok(value)", "Ok(amount)"),
        ("propose(value)", "propose(amount)"),
        ("Err(reason) => { return decline(reason) }", ""),
        ("Err(reason)", "Ok(reason)"),
        ("else {", "{"),
        ("return hold(amount)", ""),
        ("return hold(amount)", "return positive(amount)"),
        ("return hold(amount)", "perform Pay(amount)"),
        ("return hold(amount)", "return hold(amount) return hold(amount)"),
        ("let verified", "let document"),
        ("Reader => 18450, Checker => Ok(18450)", "Checker => Ok(18450)"),
    ] {
        let source = REVIEW.replace(before, after);
        assert_ne!(source, REVIEW);
        assert!(compile(source.as_bytes()).is_err(), "accepted {before} -> {after}");
    }
}

const SPLIT: &str = r#"stane "next"
fn result(n: Int) -> Int { return n }
agent Auto(Bool) -> Int
agent Manual(Bool) -> Int
task Route(eligible: Bool) -> Int {
    allow { Auto.ask, Manual.ask }
    budget { calls 1 input 5 output 2 }
    if eligible {
        let reply = ask Auto<Int>(eligible)
        return result(reply)
    } else {
        let reply = ask Manual<Int>(eligible)
        return result(reply)
    }
}
mock Route(true) { Auto => 12 }
"#;

#[test]
fn exclusive_arms_share_a_single_call_budget_and_mock_names_follow_the_selected_arm() {
    let task = compile(SPLIT.as_bytes()).unwrap();
    assert_eq!(task.call_count(), 1);
    assert_eq!(task.run_mock().unwrap(), "12");
    let mut host = Host::new(&["19"]);
    assert_eq!(task.run(b"false", &mut host).unwrap(), "19");
    assert_eq!(host.calls, [("Manual".into(), "false".into())]);
    let wrong = SPLIT.replace("Auto =>", "Manual =>");
    assert!(compile(wrong.as_bytes()).unwrap().run_mock().is_err());
    let missing = REVIEW.replace(", Checker => Ok(18450)", "");
    assert!(compile(missing.as_bytes()).unwrap().run_mock().is_err());
    let surplus = REVIEW.replace("Reader => 18450", "Reader => 0");
    assert!(compile(surplus.as_bytes()).unwrap().run_mock().is_err());
    let early = missing.replace("Reader => 18450", "Reader => 0");
    assert_eq!(playback(&early), "Err(Stop.InvalidAmount)");
}

#[test]
fn branch_entry_never_replenishes_the_parent_budget() {
    let input = br#""quote""#;
    for (before, after, count) in [
        ("input 128", "input 7", 1),
        ("output 128", "output 8", 2),
        ("output 128", "output 3", 1),
    ] {
        let task = compile(REVIEW.replace(before, after).as_bytes()).unwrap();
        let mut host = Host::new(&["123", "Ok(123)"]);
        assert!(task.run(input, &mut host).unwrap_err().starts_with("ST310"));
        assert_eq!(host.calls.len(), count);
    }
}

const CHILD: &str = r#"stane "next"
enum Offer { Refused, Price(Option<Int>) }
fn decline(v: Offer) -> Int { return -1 }
fn missing(v: Option<Int>) -> Int { return 0 }
fn keep(v: Int) -> Int { return v }
agent Inspect(Text) -> Offer
agent Verify(Int) -> Int
agent Report(Int) -> Int
child Read(document: Text) -> Int {
    allow { Inspect.ask, Verify.ask }
    budget { calls 2 input 128 output 128 }
    let offer = ask Inspect<Offer>(document)
    match offer {
        Offer.Refused => { return decline(offer) }
        Offer.Price(price) => {
            match price {
                Some(amount) => {
                    let checked = ask Verify<Int>(amount)
                    return keep(checked)
                },
                None => { return missing(price) }
            }
        }
    }
}
task Estimate(document: Text) -> Int {
    allow { Read.delegate, Report.ask }
    budget { calls 3 input 160 output 160 }
    let n = delegate Read<Int>(document)
    let answer = ask Report<Int>(n)
    return keep(answer)
}
mock Estimate("quote") { Inspect => Offer.Price(Some(12)), Verify => 12, Report => 12 }
"#;

#[test]
fn payload_matches_in_a_child_rejoin_the_parent_after_different_number_of_asks() {
    let task = compile(CHILD.as_bytes()).unwrap();
    assert_eq!(task.call_count(), 3);
    assert_eq!(task.run_mock().unwrap(), "12");
    for (reply, expected) in [("Offer.Refused", "-1"), ("Offer.Price(None)", "0")] {
        let text = CHILD.replace("Offer.Price(Some(12)), Verify => 12, Report => 12",
                                 &format!("{reply}, Report => {expected}"));
        assert_eq!(playback(&text), expected);
        let replies = [reply, expected];
        let mut host = Host::new(&replies);
        assert_eq!(task.run(br#""quote""#, &mut host).unwrap(), expected);
        assert_eq!(host.calls[1], ("Report".into(), expected.into()));
    }
    // The child reserves its full two calls, even on an early return.
    assert!(compile(CHILD.replace("calls 3", "calls 2").as_bytes()).is_err());
    assert!(compile(CHILD.replace("Offer.Refused =>", "Offer.Price =>").as_bytes()).is_err());
    assert!(compile(CHILD.replace("None => { return missing(price) }", "").as_bytes()).is_err());
    assert!(compile(CHILD.replace("Some(amount)", "Some(offer)").as_bytes()).is_err());
}

#[test]
fn early_exit_can_have_an_empty_mock_and_nesting_is_bounded() {
    let source = SPLIT.replace("fn result", "fn skip(flag: Bool) -> Int { return 0 }\nfn result")
        .replace("if eligible {", "if eligible { return skip(eligible) } else { if eligible {")
        .replace("mock Route(true) { Auto => 12 }", "}\nmock Route(true) {}");
    assert_eq!(playback(&source), "0");
    let mut nested = source;
    for _ in 0..15 {
        nested = nested.replacen("return skip(eligible)",
            "if eligible { return skip(eligible) } else { return skip(eligible) }", 1);
    }
    assert_eq!(playback(&nested), "0");
    let over = nested.replacen("return skip(eligible)",
        "if eligible { return skip(eligible) } else { return skip(eligible) }", 1);
    assert_eq!(compile(over.as_bytes()).unwrap_err().code, "ST130");
}

//! Local read loans in pure Stane code, checked before evaluation.
use stane::program::{compile, Program};

fn module(declarations: &str) -> Program {
    let source = format!("stane \"next\"\n{declarations}");
    compile(source.as_bytes()).unwrap_or_else(|d| panic!("{d:?}\n{source}"))
}

fn rejects(declarations: &str, code: &str) {
    let source = format!("stane \"next\"\n{declarations}");
    let Err(d) = compile(source.as_bytes()) else {
        panic!("expected {code}, accepted:\n{source}");
    };
    assert_eq!(d.code, code, "{d:?}\n{source}");
}

#[test]
fn two_readers_share_a_value_and_release_before_the_owner_changes() {
    let p = module(r#"
        fn revise(n: Int) -> Int {
            var total = n
            borrow total as first
            borrow total as second
            var delta = 0
            set delta = first + second
            release first
            assert second == n
            release second
            set total = total + delta
            return total
        }
        test "inspect the revised amount" {
            var amount = revise(7)
            borrow amount as view
            assert view == 21
            release view
            set amount = amount + 1
            assert amount == 22
        }
    "#);
    assert_eq!(p.evaluate("revise", Some(b"8")).unwrap(), "24");
    let results = p.run_tests();
    assert_eq!(results.len(), 1);
    assert!(results[0].failure.is_none(), "{results:?}");
}

#[test]
fn a_pure_workflow_can_release_in_both_branches_before_reassigning() {
    let p = module(r#"
        type Order { units: Int }
        enum Decision { Accept, Decline }
        workflow review(order: Order) -> Decision {
            var total = order.units
            borrow total as view
            if view > 0 {
                release view
            } else {
                release view
                set total = 0
            }
            set total = total + 1
            if total > 1 { return Decision.Accept }
            return Decision.Decline
        }
    "#);
    for (units, expected) in [(2, "Decision.Accept"), (-1, "Decision.Decline")] {
        let order = format!("new Order {{ units: {units} }}");
        assert_eq!(p.evaluate("review", Some(order.as_bytes())).unwrap(), expected);
    }
}

#[test]
fn every_return_and_local_block_exit_requires_cleanup() {
    for source in [
        "fn f() -> Int { var total = 1 borrow total as view return total }",
        "fn f() -> Int { var total = 1 borrow total as view return view }",
        "fn f() -> Int { var total = 1 if true { borrow total as view } return total }",
        "fn f() -> Int { var total = 1 borrow total as view
            if view > 0 { if view == 1 { return 1 } } release view return total }",
        "test \"open loan\" { var total = 1 borrow total as view assert view == 1 }",
    ] {
        rejects(source, "ST183");
    }
}

#[test]
fn neither_a_second_reader_nor_a_nested_scope_can_bypass_the_write_check() {
    for body in [
        "set total = 2 release view",
        "if view > 0 { set total = 2 } release view",
        "borrow total as other release view set total = 2 release other",
        "borrow total as other release other set total = 2 release view",
        "borrow view as other release other release view",
    ] {
        rejects(
            &format!("fn f() -> Int {{ var total = 1 borrow total as view {body} return total }}"),
            "ST184",
        );
    }
}

#[test]
fn release_requires_a_live_reader_and_removes_its_name() {
    for body in [
        "release missing",
        "release total",
        "borrow total as view release view release view",
        "if true { borrow total as view release view } release view",
    ] {
        rejects(&format!("fn f() -> Int {{ var total = 1 {body} return total }}"), "ST186");
    }
    for cleanup in [
        "release view",
        "if total > 0 { release view } else { release view }",
    ] {
        rejects(
            &format!("fn f() -> Int {{ var total = 1 borrow total as view {cleanup} return view }}"),
            "ST110",
        );
    }
}

#[test]
fn continuing_if_paths_must_agree_on_reader_identity_even_when_counts_match() {
    for branch in [
        "if flag { release first }",
        "if flag { release first } else { release second }",
        "if flag { release first } else if total > 0 { release first } else { release second }",
    ] {
        rejects(
            &format!("fn f(flag: Bool) -> Int {{
                var total = 1 borrow total as first borrow total as second
                {branch}
                return total
            }}"),
            "ST185",
        );
    }
}

#[test]
fn match_arms_must_agree_before_a_write() {
    let source = "
        fn adjust(extra: Option<Int>) -> Int {
            var total = 10
            borrow total as view
            match extra {
                None => { release view }
                Some(n) => { assert view == 10 release view set total = total + n }
            }
            set total = total + 1
            return total
        }
    ";
    let p = module(source);
    assert_eq!(p.evaluate("adjust", Some(b"None")).unwrap(), "11");
    assert_eq!(p.evaluate("adjust", Some(b"Some(2)")).unwrap(), "13");
    rejects(&source.replace("None => { release view }", "None => { assert view == 10 }"), "ST185");
}

#[test]
fn cleaned_up_early_returns_do_not_consume_the_fallthrough_paths_reader() {
    let p = module("
        fn choose(extra: Option<Int>) -> Int {
            var total = 10
            borrow total as view
            match extra {
                Some(n) => {
                    if n > view {
                        release view
                        return n
                    }
                }
                None => { release view return 0 }
            }
            assert view == 10
            release view
            set total = total + 1
            return total
        }
    ");
    for (extra, expected) in [("Some(17)", "17"), ("None", "0"), ("Some(3)", "11")] {
        assert_eq!(p.evaluate("choose", Some(extra.as_bytes())).unwrap(), expected);
    }
}

#[test]
fn a_loop_that_may_run_zero_times_cannot_release_an_inherited_reader_on_fallthrough() {
    rejects(
        "fn f(xs: List<Int>) -> Int {
            var total = 1
            borrow total as view
            for item in xs limit 3 { release view }
            set total = 2
            return total
        }",
        "ST185",
    );
    let p = module("
        fn firstAbove(xs: List<Int>) -> Int {
            var total = 10
            borrow total as view
            for item in xs limit 3 {
                borrow total as other
                assert view == other
                release other
                if item > view { release view return item }
            }
            release view
            set total = 0
            return total
        }
    ");
    for (items, expected) in [("[]", "0"), ("[1, 2]", "0"), ("[3, 12, 8]", "12")] {
        assert_eq!(p.evaluate("firstAbove", Some(items.as_bytes())).unwrap(), expected);
    }
}

#[test]
fn the_quote_lesson_runs_and_reports_the_conflicting_line_before_execution() {
    let src = include_str!("../examples/borrowing/quote.stane").replace("\r\n", "\n");
    let guide = include_str!("../docs/guides/borrowing.md").replace("\r\n", "\n");
    assert!(guide.contains(src.trim_end()));
    let p = compile(src.as_bytes()).unwrap();
    let results = p.run_tests();
    assert_eq!(results.len(), 1);
    assert!(results[0].failure.is_none());
    let broken = src.replace("release budgetView", "set total = total + delivery\n    release budgetView");
    let err = compile(broken.as_bytes()).unwrap_err();
    assert_eq!(err.code, "ST184");
    assert_eq!(err.start, broken.find("set total").unwrap() + 4);
    assert!(err.message.contains("release budgetView"));
}

#[test]
fn aliases_do_not_survive_the_scope_and_a_view_cannot_be_assigned() {
    rejects("fn f() -> Int { var a = 1 borrow a as r set r = 2 release r return a }", "ST184");
    rejects("fn f() -> Int { borrow a as r var a = 1 release r return a }", "ST110");
    rejects("fn f() -> Int { var a = 1 borrow a as a release a return a }", "ST110");
    let p = module("
        fn f() -> Int {
            var total = 0
            for price in [2, 3] limit 2 {
                borrow price as item
                let cost = item + 1
                release item
                set total = total + cost
            }
            return total
        }
    ");
    assert_eq!(p.evaluate("f", None).unwrap(), "7");
}

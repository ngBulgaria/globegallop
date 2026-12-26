//! The rules a horse's code is held to as it is built (`check.rs`).

#[path = "../check.rs"]
mod check;

use check::check;

fn ride(body: &str) -> String {
    format!(
        "use gallop_horse_api::*;\n\
         pub fn ride(view: &View, memory: &mut Memory) -> Answer {{\n{body}\nAnswer::default() }}"
    )
}

/// It is refused, and the reason says this.
fn refused(code: &str, why: &str) {
    let problems = check(code).expect_err(code).join("\n");
    assert!(problems.contains(why), "{code}\n-> {problems}");
}

#[test]
fn the_example_and_ordinary_code_are_fine() {
    let example = concat!(env!("CARGO_MANIFEST_DIR"), "/example/ride.rs");
    assert_eq!(check(&std::fs::read_to_string(example).unwrap()), Ok(()));
    for body in [
        "for r in view.riders.iter().filter(|r| r.riding()) { memory[0] += r.x; }",
        "for k in 0..40 { for j in (1..=8).rev() { memory[k] += j as f32; } }",
        "let n = 3.0; if (n - 1.0..=n + 1.0).contains(&view.me.x) { memory[0] = n; }",
        "let first = &memory[1..9]; let sum: f32 = (0..8).map(|k| first[k]).sum();",
        "if matches!(view.me.held, Some(Spell::Wind | Spell::Vine)) { memory[0] = 1.0; }",
        "let list: List<f32, 8> = view.riders.iter().map(|r| r.x).collect();",
    ] {
        assert_eq!(check(&ride(body)), Ok(()), "{body}");
    }
}

#[test]
fn loops_that_may_not_end_are_refused() {
    refused(&ride("loop {}"), "line 3: `loop`");
    refused(&ride("while view.me.speed > 1.0 {}"), "`while`");
    refused(&ride("while let Some(_) = view.me.held {}"), "`while`");
    refused(&ride("for k in 0..memory.len() {}"), "a number up to");
    refused(&ride("for k in 0..101 {}"), "a number up to");
    refused(&ride("for k in 0.. {}"), "a number up to");
    refused(&ride("for k in (0..4000000).rev() {}"), "a number up to");
    refused(
        &ride("let n = (0..u32::MAX).map(|k| k * 2).max();"),
        "a range",
    );
    refused(
        &ride("let n = view.riders.iter().cycle().count();"),
        "`cycle`",
    );
    refused(&ride("let n = core::iter::repeat(1).count();"), "`repeat`");
    refused(
        "use core::iter::from_fn; pub fn ride() {}",
        "`from_fn` may never end",
    );
    refused(
        &ride("for a in 0..9 { for b in 0..9 { for c in 0..9 { for d in 0..9 {} } } }"),
        "inside each other",
    );
}

#[test]
fn functions_that_call_themselves_are_refused() {
    refused("pub fn ride() { ride() }", "`ride` calls itself");
    let round = "pub fn ride() { a(1) } fn a(n: u32) { b(n) } fn b(n: u32) { a(n) }";
    refused(round, "`a` calls itself");
    let method = "struct S; impl S { fn go(&self) { self.go() } } pub fn ride() { S.go() }";
    refused(method, "`go` calls itself");
    let passed_on = "fn a(n: &u32) -> u32 { [1].iter().map(a).sum() } pub fn ride() { a(&1); }";
    refused(passed_on, "`a` calls itself");
}

#[test]
fn ways_out_of_the_box_are_refused() {
    refused("extern crate std; pub fn ride() {}", "`extern crate`");
    refused("use std::fs; pub fn ride() {}", "`std::`");
    refused(&ride("let t = std::time::Instant::now();"), "`std::`");
    refused(&ride("crate::horse_2::ride(view, memory);"), "`crate::`");
    refused(
        "use super::horse_2::ride as other; pub fn ride() {}",
        "`super::`",
    );
    refused(
        "use core::iter::repeat as r; pub fn ride() {}",
        "`use … as …`",
    );
    refused("static A: u32 = 1; pub fn ride() {}", "`static`");
    refused("mod other; pub fn ride() {}", "`mod`");
    refused("macro_rules! m { () => {} } pub fn ride() {}", "macros");
    refused(&ride("let x = include_str!(\"/etc/passwd\");"), "macros");
    refused(&ride("unsafe { }"), "`unsafe`");
    refused(
        "extern \"C\" { fn exit(n: i32); } pub fn ride() {}",
        "`extern`",
    );
    refused("#[path = \"/x.rs\"] mod x; pub fn ride() {}", "attributes");
}

#[test]
fn a_file_that_is_no_horses_code_is_refused() {
    refused("pub fn rides() {}", "no function `ride`");
    refused("pub fn ride( {}", "line 1:");
    refused(&ride(&"// long\n".repeat(9000)), "bytes, more than");
}

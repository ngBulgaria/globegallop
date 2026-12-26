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
        "let lanes = 0..9; for k in lanes { memory[k] = 0.0; }",
        "for (k, r) in (0..16).zip(view.riders.iter()) { memory[k] = r.x; }",
        "let n = 5; memory[n..n + 3].fill(0.0); memory[1..].reverse();",
        "match view.me.speed { 0.0..=5.0 => memory[0] = 1.0, 5.0.. => memory[0] = 2.0, _ => {} }",
        "if matches!(view.me.speed, 5.0..=9.0 if (-1.0..1.0).contains(&view.me.x)) { memory[0] = 1.0; }",
        "let n = (0..9).map(|a| (0..9).map(|b| a * b).sum::<u32>()).max();",
        "for a in 0..9 { for b in 0..9 { for c in (0..9).rev().step_by(2) { memory[c] = 0.0; } } }",
    ] {
        assert_eq!(check(&ride(body)), Ok(()), "{body}");
    }
    let traits = "trait Risk { fn risk(&self) -> f32; } struct Rock(f32); struct Plan { x: f32 }
        impl Risk for Rock { fn risk(&self) -> f32 { self.0 } }
        impl Default for Plan { fn default() -> Self { Plan { x: 1.0 } } }";
    let code = traits.to_string() + &ride("memory[0] = Rock(1.0).risk() + Plan::default().x;");
    let code = code.replace("use gallop_horse_api::*;", "");
    assert_eq!(check(&code), Ok(()));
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
fn a_long_range_is_refused_wherever_it_is_written() {
    for body in [
        "let far = 0..4000000000u32; for k in far { memory[0] += k as f32; }",
        "let far = 0..u64::MAX; let n = far.map(|k| k * 2).max();",
        "let n = (0..9).flat_map(|_| 0..u64::MAX).count();",
        "let n = Iterator::count(0..u64::MAX);",
        "for k in [0..u64::MAX] { for j in k {} }",
        "for k in { 0..u64::MAX } {}",
        "for (k, r) in (0..).zip(0..) {}",
        "let n = (0..u64::MAX).filter(|k| (0..9).contains(k)).count();",
        "let first = memory[(0..u64::MAX).count()];",
    ] {
        refused(&ride(body), "line 3: a range to go through");
    }
    let given =
        "fn far() -> impl Iterator<Item = u64> { 0..u64::MAX } pub fn ride() { for k in far() {} }";
    refused(given, "a range to go through");
    let constant = "const N: u64 = u64::MAX; pub fn ride() { for k in 0..N {} }";
    refused(constant, "a range to go through");
    refused(
        &ride("for k in core::ops::RangeInclusive::new(0, u64::MAX) {}"),
        "`RangeInclusive`",
    );
    refused(
        &ride("let r = core::ops::Range { start: 0, end: u64::MAX };"),
        "`Range`",
    );
    refused(
        "use core::ops::RangeFrom; pub fn ride() {}",
        "`RangeFrom` is not",
    );
}

#[test]
fn ranges_inside_each_other_count_as_loops() {
    let deep = "let n = (0..99).map(|_| (0..99).map(|_| (0..99).map(|_| (0..99).count()).max()).max()).max();";
    assert_eq!(check(&ride(deep)), Ok(()), "three deep");
    let deeper = deep.replace("(0..99).count()", "(0..99).map(|k| k * 2).max()");
    refused(&ride(&deeper), "inside each other");
    let mixed =
        "for a in 0..99 { for b in 0..99 { for c in 0..99 { (0..99).for_each(|d| {}); } } }";
    refused(&ride(mixed), "inside each other");
}

#[test]
fn what_matches_holds_is_looked_into() {
    refused(
        &ride("let b = matches!(1, _ if { loop {} });"),
        "line 3: `loop`",
    );
    refused(
        &ride("let b = matches!({ while true {} 1 }, 1);"),
        "`while`",
    );
    let file = "let b = matches!(include_str!(\"/etc/hostname\"), \"x\");";
    refused(&ride(file), "macros");
    refused(&ride("let b = matches!(std::env::args(), _);"), "`std::`");
    refused(&ride("let b = matches!(1);"), "can't be read");
    let itself = "fn a() -> bool { matches!(a(), true) } pub fn ride() { a(); }";
    refused(itself, "`a` calls itself");
}

/// Rust calls these without their name, so what never ends in them would not
/// be noticed.
#[test]
fn of_rusts_traits_only_default_can_be_implemented() {
    for code in [
        "struct E; impl Iterator for E { type Item = u32; fn next(&mut self) -> Option<u32> { Some(1) } }",
        "struct V; impl core::ops::Add for V { type Output = V; fn add(self, o: V) -> V { self + o } }",
        "struct V; impl PartialEq for V { fn eq(&self, o: &V) -> bool { self == o } }",
        "struct A; struct B; impl From<A> for B { fn from(a: A) -> B { a.into() } }",
        "struct D; impl Drop for D { fn drop(&mut self) { let another = D; } }",
        "trait Next {} struct E; impl core::iter::Next for E {}",
    ] {
        refused(&format!("{code} pub fn ride() {{}}"), "only `Default`");
    }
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

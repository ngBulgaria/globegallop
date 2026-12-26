//! What a horse's code may not do, checked as it is built (M31 A).
//!
//! These rules catch honest mistakes that would stop the game for everybody:
//! a loop that never ends can't be stopped from outside, as a crash can. They
//! also close the ways around having no standard library. They don't replace
//! reading the code before it is merged.

use std::collections::{BTreeMap, BTreeSet};

use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, Item, Pat, Token, UseTree};

/// The longest range to go through, and how many loops may be inside each
/// other.
const RANGE_MAX: u64 = 100;
const NESTED_MAX: usize = 3;
/// The largest file.
const SIZE_MAX: usize = 64 * 1024;
/// Iterators without an end.
const ENDLESS: [&str; 6] = [
    "repeat",
    "repeat_n",
    "repeat_with",
    "cycle",
    "from_fn",
    "successors",
];
/// Ranges by their names, which can be made without `..`.
const RANGES: [&str; 3] = ["Range", "RangeFrom", "RangeInclusive"];

/// Is this a horse's code the game can run? If not, everything wrong with it,
/// each with its line.
pub fn check(code: &str) -> Result<(), Vec<String>> {
    if code.len() > SIZE_MAX {
        return Err(vec![format!("{} bytes, more than {SIZE_MAX}", code.len())]);
    }
    let file = match syn::parse_file(code) {
        Ok(file) => file,
        Err(e) => return Err(vec![format!("line {}: {e}", e.span().start().line)]),
    };
    let own_trait = |i: &Item| match i {
        Item::Trait(t) => Some(t.ident.to_string()),
        _ => None,
    };
    let mut checker = Checker {
        own_traits: file.items.iter().filter_map(own_trait).collect(),
        ..Checker::default()
    };
    checker.visit_file(&file);
    let rides = |i: &Item| matches!(i, Item::Fn(f) if f.sig.ident == "ride");
    if !file.items.iter().any(rides) {
        checker.problems.push("no function `ride`".into());
    }
    checker.find_recursion();
    if checker.problems.is_empty() {
        Ok(())
    } else {
        Err(checker.problems)
    }
}

#[derive(Default)]
struct Checker {
    problems: Vec<String>,
    /// How deep in loops over lists and ranges we are.
    nested: usize,
    /// The traits this code declares itself.
    own_traits: BTreeSet<String>,
    /// The functions we are in, and every name each function uses.
    inside: Vec<String>,
    uses: BTreeMap<String, BTreeSet<String>>,
}

impl Checker {
    fn refuse(&mut self, at: impl Spanned, what: &str) {
        let line = at.span().start().line;
        self.problems.push(format!("line {line}: {what}"));
    }

    fn uses(&mut self, name: String) {
        for f in &self.inside {
            self.uses.entry(f.clone()).or_default().insert(name.clone());
        }
    }

    fn function(&mut self, name: String, visit: impl FnOnce(&mut Self)) {
        self.uses.entry(name.clone()).or_default();
        // A loop around a function doesn't run it.
        let nested = std::mem::take(&mut self.nested);
        self.inside.push(name);
        visit(self);
        self.inside.pop();
        self.nested = nested;
    }

    /// What is inside a loop, one deeper than what is around it.
    fn looped(&mut self, at: impl Spanned, visit: impl FnOnce(&mut Self)) {
        self.nested += 1;
        if self.nested > NESTED_MAX {
            let what = format!("more than {NESTED_MAX} loops inside each other");
            self.refuse(at, &what);
        }
        visit(self);
        self.nested -= 1;
    }

    /// A range nothing goes through: only its ends are looked at.
    fn ends_of(&mut self, range: &syn::ExprRange) {
        for end in [&range.start, &range.end].into_iter().flatten() {
            self.visit_expr(end);
        }
    }

    fn check_name(&mut self, at: impl Spanned, name: &str) {
        if ENDLESS.contains(&name) {
            self.refuse(at, &format!("`{name}` may never end"));
        } else if RANGES.contains(&name) {
            self.refuse(at, &format!("`{name}` is not allowed: write `0..N`"));
        }
    }

    /// Functions that end up using themselves. Any use of a function's name
    /// counts as a call: two of the same name are taken for one.
    fn find_recursion(&mut self) {
        for name in self.uses.keys() {
            let mut reached = BTreeSet::new();
            let mut next = vec![name];
            while let Some(f) = next.pop() {
                for used in self.uses.get(f).into_iter().flatten() {
                    if reached.insert(used) {
                        next.push(used);
                    }
                }
            }
            if reached.contains(name) {
                let problem = format!(
                    "function `{name}` calls itself, maybe through another (or something else has its name: rename it)"
                );
                self.problems.push(problem);
            }
        }
    }

    fn check_path_start(&mut self, at: impl Spanned, first: &str) {
        if matches!(first, "std" | "alloc" | "crate" | "super") {
            self.refuse(
                at,
                &format!("`{first}::` is out of reach: only `core` and `gallop_horse_api`"),
            );
        }
    }
}

/// Is this range's end a plain number up to [`RANGE_MAX`]?
fn short(range: &syn::ExprRange) -> bool {
    let number = |e: &Expr| match e {
        Expr::Lit(l) => match &l.lit {
            syn::Lit::Int(n) => n.base10_parse::<u64>().ok(),
            _ => None,
        },
        _ => None,
    };
    let start = range.start.as_deref().and_then(number);
    let end = range.end.as_deref().and_then(number);
    start.is_some() && end.is_some_and(|n| n <= RANGE_MAX)
}

/// The range this is, maybe in brackets.
fn as_range(e: &Expr) -> Option<&syn::ExprRange> {
    match e {
        Expr::Range(r) => Some(r),
        Expr::Paren(p) => as_range(&p.expr),
        _ => None,
    }
}

/// Does a range start this chain of calls, as in `(0..9).rev()`?
fn from_range(e: &Expr) -> bool {
    match e {
        Expr::MethodCall(c) => from_range(&c.receiver),
        _ => as_range(e).is_some(),
    }
}

/// What `matches!` holds: `value, pattern if condition`.
struct Matches {
    value: Expr,
    pattern: Pat,
    condition: Option<Expr>,
}

impl Parse for Matches {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let value = input.parse()?;
        input.parse::<Token![,]>()?;
        let pattern = Pat::parse_multi_with_leading_vert(input)?;
        let condition = match input.parse::<Option<Token![if]>>()? {
            Some(_) => Some(input.parse()?),
            None => None,
        };
        input.parse::<Option<Token![,]>>()?;
        Ok(Self {
            value,
            pattern,
            condition,
        })
    }
}

impl<'a> Visit<'a> for Checker {
    fn visit_expr_loop(&mut self, e: &'a syn::ExprLoop) {
        self.refuse(e, "`loop` may never end: use `for`");
        visit::visit_expr_loop(self, e);
    }

    fn visit_expr_while(&mut self, e: &'a syn::ExprWhile) {
        self.refuse(e, "`while` may never end: use `for`");
        visit::visit_expr_while(self, e);
    }

    fn visit_expr_for_loop(&mut self, e: &'a syn::ExprForLoop) {
        e.attrs.iter().for_each(|a| self.visit_attribute(a));
        self.visit_pat(&e.pat);
        self.visit_expr(&e.expr);
        self.looped(e, |c| c.visit_block(&e.body));
    }

    /// Wherever a range is written, something may go through it, also later
    /// and elsewhere; the places where nothing can don't come here.
    fn visit_expr_range(&mut self, r: &'a syn::ExprRange) {
        if !short(r) {
            let what = format!(
                "a range to go through is `0..N` with N a number up to {RANGE_MAX} \
                 (others only as `list[a..b]`, `(a..b).contains(…)` or a pattern)"
            );
            self.refuse(r, &what);
        }
        visit::visit_expr_range(self, r);
    }

    fn visit_expr_index(&mut self, i: &'a syn::ExprIndex) {
        self.visit_expr(&i.expr);
        match as_range(&i.index) {
            Some(range) => self.ends_of(range),
            None => self.visit_expr(&i.index),
        }
    }

    fn visit_pat(&mut self, p: &'a Pat) {
        match p {
            Pat::Range(range) => self.ends_of(range),
            _ => visit::visit_pat(self, p),
        }
    }

    fn visit_expr_method_call(&mut self, c: &'a syn::ExprMethodCall) {
        let name = c.method.to_string();
        self.check_name(c, &name);
        // `(a..b).contains(…)` goes through nothing; `(0..9).map(…)` is a
        // loop as `for` is.
        let range = as_range(&c.receiver);
        let within = range.filter(|_| name == "contains");
        self.uses(name);
        match within {
            Some(range) => self.ends_of(range),
            None => self.visit_expr(&c.receiver),
        }
        if let Some(types) = &c.turbofish {
            self.visit_angle_bracketed_generic_arguments(types);
        }
        for arg in &c.args {
            match arg {
                Expr::Closure(f) if within.is_none() && from_range(&c.receiver) => {
                    self.looped(f, |inner| inner.visit_expr(arg));
                }
                _ => self.visit_expr(arg),
            }
        }
    }

    fn visit_expr_unsafe(&mut self, e: &'a syn::ExprUnsafe) {
        self.refuse(e, "`unsafe` is not allowed");
    }

    fn visit_path(&mut self, p: &'a syn::Path) {
        let names: Vec<String> = p.segments.iter().map(|s| s.ident.to_string()).collect();
        self.check_path_start(p, &names[0]);
        names.iter().for_each(|name| self.check_name(p, name));
        if let Some(last) = names.last() {
            self.uses(last.clone());
        }
        visit::visit_path(self, p);
    }

    fn visit_item_use(&mut self, u: &'a syn::ItemUse) {
        fn starts(tree: &UseTree, out: &mut Vec<String>) {
            match tree {
                UseTree::Path(p) => out.push(p.ident.to_string()),
                UseTree::Name(n) => out.push(n.ident.to_string()),
                UseTree::Rename(r) => out.push(r.ident.to_string()),
                UseTree::Glob(_) => {}
                UseTree::Group(g) => g.items.iter().for_each(|t| starts(t, out)),
            }
        }
        /// The names taken in, and whether one is given another name.
        fn ends(tree: &UseTree, out: &mut Vec<String>) -> bool {
            match tree {
                UseTree::Path(p) => ends(&p.tree, out),
                UseTree::Name(n) => {
                    out.push(n.ident.to_string());
                    false
                }
                UseTree::Rename(_) => true,
                UseTree::Glob(_) => false,
                UseTree::Group(g) => {
                    let mut renamed = false;
                    for t in &g.items {
                        renamed |= ends(t, out);
                    }
                    renamed
                }
            }
        }
        let mut first = Vec::new();
        starts(&u.tree, &mut first);
        for name in first {
            self.check_path_start(u, &name);
        }
        let mut last = Vec::new();
        if ends(&u.tree, &mut last) {
            self.refuse(u, "`use … as …` is not allowed");
        }
        for name in last {
            self.check_name(u, &name);
        }
    }

    fn visit_item_impl(&mut self, i: &'a syn::ItemImpl) {
        // Rust calls the others by itself (`+`, `==`, `for`, `into`, the end
        // of a value), so one that never ends doesn't show by its name.
        if let Some((path, _)) = &i.trait_ {
            let own = path
                .get_ident()
                .is_some_and(|name| self.own_traits.contains(&name.to_string()));
            if !own && !path.is_ident("Default") {
                let what = "of Rust's traits only `Default` can be implemented (others: `#[derive]`, or a function)";
                self.refuse(path, what);
            }
        }
        visit::visit_item_impl(self, i);
    }

    fn visit_item_fn(&mut self, f: &'a syn::ItemFn) {
        self.function(f.sig.ident.to_string(), |c| visit::visit_item_fn(c, f));
    }

    fn visit_impl_item_fn(&mut self, f: &'a syn::ImplItemFn) {
        self.function(f.sig.ident.to_string(), |c| visit::visit_impl_item_fn(c, f));
    }

    fn visit_trait_item_fn(&mut self, f: &'a syn::TraitItemFn) {
        self.function(f.sig.ident.to_string(), |c| {
            visit::visit_trait_item_fn(c, f)
        });
    }

    fn visit_item(&mut self, i: &'a Item) {
        match i {
            Item::ExternCrate(_) => self.refuse(i, "`extern crate` is not allowed"),
            Item::ForeignMod(_) => self.refuse(i, "`extern` is not allowed"),
            Item::Static(_) => self.refuse(i, "`static` is not allowed: use the memory"),
            Item::Mod(_) => self.refuse(i, "`mod` is not allowed: one file is all"),
            Item::Macro(_) => self.refuse(i, "macros are not allowed"),
            _ => {}
        }
        visit::visit_item(self, i);
    }

    fn visit_macro(&mut self, m: &'a syn::Macro) {
        if !m.path.is_ident("matches") {
            return self.refuse(m, "macros other than `matches!` are not allowed");
        }
        // Its inside is only words to the parser: read here as the code it is.
        match m.parse_body::<Matches>() {
            Ok(inside) => {
                self.visit_expr(&inside.value);
                self.visit_pat(&inside.pattern);
                if let Some(condition) = &inside.condition {
                    self.visit_expr(condition);
                }
            }
            Err(e) => self.refuse(m, &format!("`matches!` can't be read: {e}")),
        }
    }

    fn visit_attribute(&mut self, a: &'a syn::Attribute) {
        if !(a.path().is_ident("doc") || a.path().is_ident("derive")) {
            self.refuse(a, "attributes other than `#[derive]` are not allowed");
        }
    }
}

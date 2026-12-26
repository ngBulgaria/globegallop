//! What a horse's code may not do, checked as it is built (M31 A).
//!
//! These rules catch honest mistakes that would stop the game for everybody:
//! a loop that never ends can't be stopped from outside, as a crash can. They
//! also close the ways around having no standard library. They don't replace
//! reading the code before it is merged.

use std::collections::{BTreeMap, BTreeSet};

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, Item, UseTree};

/// The longest range a `for` may run over, and how deep they may be nested.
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
    let mut checker = Checker::default();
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
    /// How deep in `for` loops we are.
    nested: usize,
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

/// Does a range start this chain of calls, as in `(0..9).rev()`?
fn range_in(e: &Expr) -> Option<&syn::ExprRange> {
    match e {
        Expr::Range(r) => Some(r),
        Expr::Paren(p) => range_in(&p.expr),
        Expr::Group(g) => range_in(&g.expr),
        Expr::Reference(r) => range_in(&r.expr),
        Expr::MethodCall(c) => range_in(&c.receiver),
        _ => None,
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
        if range_in(&e.expr).is_some_and(|r| !short(r)) {
            let what =
                format!("a `for` runs over a list or `0..N` with N a number up to {RANGE_MAX}");
            self.refuse(&e.expr, &what);
        }
        self.nested += 1;
        if self.nested > NESTED_MAX {
            self.refuse(
                e,
                &format!("more than {NESTED_MAX} `for` inside each other"),
            );
        }
        visit::visit_expr_for_loop(self, e);
        self.nested -= 1;
    }

    fn visit_expr_method_call(&mut self, c: &'a syn::ExprMethodCall) {
        let name = c.method.to_string();
        if ENDLESS.contains(&name.as_str()) {
            self.refuse(c, &format!("`{name}` may never end"));
        }
        // `(0..n).map(…)` is a loop too; `(a..b).contains(…)` is not.
        if name != "contains"
            && let Expr::Paren(p) = &*c.receiver
            && range_in(&p.expr).is_some_and(|r| !short(r))
        {
            let what = format!("a range to go through is `0..N` with N a number up to {RANGE_MAX}");
            self.refuse(c, &what);
        }
        self.uses(name);
        visit::visit_expr_method_call(self, c);
    }

    fn visit_expr_unsafe(&mut self, e: &'a syn::ExprUnsafe) {
        self.refuse(e, "`unsafe` is not allowed");
    }

    fn visit_path(&mut self, p: &'a syn::Path) {
        let names: Vec<String> = p.segments.iter().map(|s| s.ident.to_string()).collect();
        self.check_path_start(p, &names[0]);
        if let Some(last) = names.last() {
            if ENDLESS.contains(&last.as_str()) {
                self.refuse(p, &format!("`{last}` may never end"));
            }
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
        for name in last.iter().filter(|n| ENDLESS.contains(&n.as_str())) {
            self.refuse(u, &format!("`{name}` may never end"));
        }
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
        // `matches!` holds a pattern and maybe a condition, which isn't
        // looked into; nothing else is needed.
        if !m.path.is_ident("matches") {
            self.refuse(m, "macros other than `matches!` are not allowed");
        }
    }

    fn visit_attribute(&mut self, a: &'a syn::Attribute) {
        if !(a.path().is_ident("doc") || a.path().is_ident("derive")) {
            self.refuse(a, "attributes other than `#[derive]` are not allowed");
        }
    }
}

//! Finds syntax and standard library paths that need a minimum Rust version.
//!
//! Names are resolved within one file. Whenever a name could refer to something
//! outside the standard library, nothing is reported.

use std::cell::Cell;
use std::collections::HashMap;
use std::mem;

use proc_macro2::{LineColumn, Span};
use semver::Version;
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Attribute, BinOp, Block, Expr, ExprBinary, ExprClosure, ExprConst, ExprPath, GenericParam,
    Generics, Ident, ImplItemFn, Item, ItemEnum, ItemFn, ItemImpl, ItemMod, ItemStruct, ItemTrait,
    ItemTraitAlias, ItemType, ItemUnion, ItemUse, Local, Path, ReturnType, Stmt, TraitItem,
    TraitItemFn, TypeImplTrait, UseTree,
};

use crate::analysis::{Finding, Location, Table};
use crate::walk::{HiddenCrates, SourceFile, brace_position};

/// Table names of the language features that `scan` can detect.
#[cfg(test)]
pub const RULES: &[&str] = &[
    "let_else",
    "generic_associated_types",
    "async_fn_in_trait",
    "return_position_impl_trait_in_trait",
    "inline_const",
    "async_closure",
    "let_chains",
];

/// The names that a finding takes for the crates of the standard library. Whether
/// that is right is known only after the whole package has been read.
#[derive(Clone, Copy, Default)]
pub struct Assumptions {
    /// Whether each of [`STD_CRATES`] must not be renamed.
    not_renamed: [bool; 3],
    /// Whether none of the package's modules may have an item with this name,
    /// because a glob import could bring it in.
    not_in_glob: [bool; 3],
}

impl Assumptions {
    fn hold(self, hidden: &HiddenCrates) -> bool {
        let agree = |assumed: [bool; 3], hidden: &[String]| {
            let mut names = STD_CRATES.iter().zip(assumed);
            names.all(|(name, assumed)| !assumed || hidden.iter().all(|h| h != name))
        };
        agree(self.not_renamed, &hidden.renamed) && agree(self.not_in_glob, &hidden.glob)
    }
}

/// Removes the findings of a package that rely on a hidden crate.
pub fn keep_certain(findings: Vec<(Finding, Assumptions)>, hidden: &HiddenCrates) -> Vec<Finding> {
    let findings = findings.into_iter();
    findings
        .filter(|(_, assumptions)| assumptions.hold(hidden))
        .map(|(finding, _)| finding)
        .collect()
}

/// Reports everything in `file` that has a version in `table`. Use
/// [`keep_certain`] once the whole package has been scanned.
pub fn scan(file: &SourceFile, table: &Table) -> Vec<(Finding, Assumptions)> {
    let mut scanner = Scanner {
        file,
        table,
        findings: Vec::new(),
        assumptions: Cell::default(),
        scopes: vec![Scope::with_removed(file.ast.items.iter(), file, None)],
    };
    scanner.visit_file(&file.ast);
    scanner.findings
}

pub(crate) const STD_CRATES: [&str; 3] = ["std", "core", "alloc"];

/// Lists the names of standard library crates that `items` give to something
/// else.
pub(crate) fn renamed_std_crates<'a>(items: impl Iterator<Item = &'a Item>) -> Vec<String> {
    let scope = Scope::new(items);
    let is_renamed = |crate_name: &&str| {
        let bindings = scope.names.get(*crate_name);
        bindings.into_iter().flatten().any(|binding| match binding {
            Binding::Other => true,
            Binding::Import(path) => match &path.names[..] {
                // Every item reached `std` no later than `core` and `alloc`.
                [source] if *crate_name == "std" => !STD_CRATES.contains(&source.as_str()),
                [source] => source != crate_name,
                _ => true,
            },
        })
    };
    let renamed = STD_CRATES.iter().copied().filter(is_renamed);
    renamed.map(String::from).collect()
}

struct Scanner<'a> {
    file: &'a SourceFile,
    table: &'a Table,
    findings: Vec<(Finding, Assumptions)>,
    /// What the path that is being resolved relies on. If one of these is wrong,
    /// nothing may be reported for it.
    assumptions: Cell<Assumptions>,
    /// The scopes of the current module, innermost last.
    scopes: Vec<Scope>,
}

impl Scanner<'_> {
    fn report(&mut self, version: &Version, label: &str, span: Span, assumptions: Assumptions) {
        let finding = Finding {
            version: version.clone(),
            label: label.to_string(),
            location: Location {
                file: self.file.path.clone(),
                line: u32::try_from(span.start().line).ok(),
            },
        };
        self.findings.push((finding, assumptions));
    }

    /// Reports a language feature, unless the table does not know it.
    fn feature(&mut self, name: &str, label: &str, span: Span) {
        if let Some(version) = self.table.features.get(name) {
            self.report(version, label, span, Assumptions::default());
        }
    }

    /// Reports the newest item on the path that `resolve` returns, if there is
    /// one in the standard library.
    fn api(&mut self, resolve: impl FnOnce(&Self) -> Option<Vec<String>>, span: Span) {
        self.assumptions.take();
        let names = resolve(self);
        let assumptions = self.assumptions.take();
        let Some(names) = names else {
            return;
        };
        let mut newest: Option<(&Version, String)> = None;
        for end in 2..=names.len() {
            let prefix = names[..end].join("::");
            let version = self.table.apis.get(&prefix);
            if let Some(version) =
                version.filter(|v| newest.as_ref().is_none_or(|(newest, _)| v > newest))
            {
                newest = Some((version, prefix));
            }
        }
        // Every Rust has the APIs of 1.0.0.
        if let Some((version, label)) = newest.filter(|(v, _)| **v > Version::new(1, 0, 0)) {
            self.report(version, &label, span, assumptions);
        }
    }

    /// Returns the full path if `path` certainly points into the standard
    /// library. Only the innermost `depth` scopes are searched for its first name.
    fn resolve(&self, path: &NamePath, depth: usize, fuel: usize) -> Option<Vec<String>> {
        let (first, rest) = path.names.split_first()?;
        let mut names = if path.absolute {
            self.is_std_crate(first).then(|| vec![first.clone()])?
        } else {
            self.resolve_name(first, depth, fuel)?
        };
        names.extend_from_slice(rest);
        Some(names)
    }

    /// Does the same for the path of an import.
    fn resolve_import(&self, path: &NamePath, depth: usize, fuel: usize) -> Option<Vec<String>> {
        // In edition 2015 it starts at the crate root, where the names of this
        // module mean nothing.
        self.resolve(path, depth, fuel)
            .filter(|names| !self.file.edition_2015 || *names == path.names)
    }

    fn resolve_name(&self, name: &str, depth: usize, fuel: usize) -> Option<Vec<String>> {
        let fuel = fuel.checked_sub(1)?;
        let mut passed_glob = false;
        // What the name means in builds with the removed items.
        let mut gated: Vec<Vec<String>> = Vec::new();
        let is_certain = |target: &[String], gated: &[Vec<String>]| {
            gated.iter().all(|g| is_same_item(target, g))
        };
        for (index, scope) in self.scopes[..depth].iter().enumerate().rev() {
            if let Some(bindings) = scope.names.get(name) {
                if passed_glob {
                    // The glob may have brought in another item with this name.
                    return None;
                }
                let mut targets = bindings
                    .iter()
                    .map(|binding| self.resolve_binding(binding, name, index, fuel));
                let target = targets.next()??;
                let agree = targets.all(|other| other.as_ref() == Some(&target));
                return (agree && is_certain(&target, &gated)).then_some(target);
            }
            for binding in scope.removed.get(name).into_iter().flatten() {
                gated.push(self.resolve_binding(binding, name, index, fuel)?);
            }
            passed_glob |= scope.has_glob;
        }
        if passed_glob {
            self.assume(name, |assumptions| &mut assumptions.not_in_glob);
        }
        let target = vec![name.to_string()];
        (self.is_std_crate(name) && is_certain(&target, &gated)).then_some(target)
    }

    /// Returns the full path of what `name` stands for in the scope at `index`.
    fn resolve_binding(
        &self,
        binding: &Binding,
        name: &str,
        index: usize,
        fuel: usize,
    ) -> Option<Vec<String>> {
        match binding {
            Binding::Other => None,
            // `use std;` does not refer to itself.
            Binding::Import(path) if path.names[0] == name => {
                self.resolve_import(path, index, fuel)
            }
            Binding::Import(path) => self.resolve_import(path, index + 1, fuel),
        }
    }

    /// Returns whether `name` is a standard library crate, assuming that it is not
    /// renamed.
    fn is_std_crate(&self, name: &str) -> bool {
        self.assume(name, |assumptions| &mut assumptions.not_renamed);
        STD_CRATES.contains(&name)
    }

    fn assume(&self, name: &str, list: impl FnOnce(&mut Assumptions) -> &mut [bool; 3]) {
        if let Some(index) = STD_CRATES.iter().position(|known| *known == name) {
            let mut assumptions = self.assumptions.get();
            list(&mut assumptions)[index] = true;
            self.assumptions.set(assumptions);
        }
    }

    fn with_scope(&mut self, scope: Scope, visit: impl FnOnce(&mut Self)) {
        self.scopes.push(scope);
        visit(self);
        self.scopes.pop();
    }

    /// Checks trait items whose syntax an attribute macro could rewrite.
    fn trait_item(&mut self, item: &TraitItem) {
        match item {
            TraitItem::Type(ty) if only_builtin(&ty.attrs) => {
                if !ty.generics.params.is_empty() {
                    self.feature(
                        "generic_associated_types",
                        "generic associated types",
                        ty.type_token.span,
                    );
                }
            }
            TraitItem::Fn(f) if only_builtin(&f.attrs) => {
                if let Some(token) = f.sig.asyncness {
                    self.feature("async_fn_in_trait", "async fn in trait", token.span);
                }
                if returns_impl_trait(&f.sig.output) {
                    self.feature(
                        "return_position_impl_trait_in_trait",
                        "impl Trait in trait return",
                        f.sig.output.span(),
                    );
                }
            }
            _ => {}
        }
    }
}

/// Visits a node with the generic parameters of the node in scope.
macro_rules! visit_with_generics {
    ($($method:ident: $ty:ty => $($generics:ident).+;)*) => {
        $(fn $method(&mut self, node: &'ast $ty) {
            self.with_scope(Scope::generics(&node.$($generics).+), |this| {
                visit::$method(this, node);
            });
        })*
    };
}

impl<'ast> Visit<'ast> for Scanner<'_> {
    visit_with_generics! {
        visit_item_fn: ItemFn => sig.generics;
        visit_impl_item_fn: ImplItemFn => sig.generics;
        visit_trait_item_fn: TraitItemFn => sig.generics;
        visit_item_impl: ItemImpl => generics;
        visit_item_struct: ItemStruct => generics;
        visit_item_enum: ItemEnum => generics;
        visit_item_union: ItemUnion => generics;
        visit_item_type: ItemType => generics;
        visit_item_trait_alias: ItemTraitAlias => generics;
    }

    fn visit_attribute(&mut self, _: &'ast Attribute) {}

    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if let Some((brace, items)) = &node.content {
            let brace = brace_position(&brace.span);
            // A module does not see the names of its parent.
            let scope = Scope::with_removed(items.iter(), self.file, brace);
            let outer = mem::replace(&mut self.scopes, vec![scope]);
            visit::visit_item_mod(self, node);
            self.scopes = outer;
        }
    }

    fn visit_block(&mut self, node: &'ast Block) {
        let items = node.stmts.iter().filter_map(|stmt| match stmt {
            Stmt::Item(item) => Some(item),
            _ => None,
        });
        let brace = brace_position(&node.brace_token.span);
        let scope = Scope::with_removed(items, self.file, brace);
        self.with_scope(scope, |this| visit::visit_block(this, node));
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        for import in imports(node) {
            let resolve = |this: &Self| {
                this.resolve_import(&import.path, this.scopes.len(), MAX_IMPORT_CHAIN)
            };
            self.api(resolve, import.span);
        }
    }

    fn visit_path(&mut self, node: &'ast Path) {
        if let Some(first) = node.segments.first() {
            let path = NamePath::new(node);
            let resolve = |this: &Self| this.resolve(&path, this.scopes.len(), MAX_IMPORT_CHAIN);
            self.api(resolve, first.ident.span());
        }
        visit::visit_path(self, node);
    }

    fn visit_expr_path(&mut self, node: &'ast ExprPath) {
        if node.path.get_ident().is_none() {
            visit::visit_expr_path(self, node);
        }
        // A single name may be a local variable. If it is an import instead, the
        // `use` item has been reported.
    }

    fn visit_local(&mut self, node: &'ast Local) {
        if node.init.as_ref().is_some_and(|i| i.diverge.is_some()) {
            self.feature("let_else", "let-else", node.let_token.span);
        }
        visit::visit_local(self, node);
    }

    fn visit_item_trait(&mut self, node: &'ast ItemTrait) {
        if only_builtin(&node.attrs) {
            for item in &node.items {
                self.trait_item(item);
            }
        }
        self.with_scope(Scope::generics(&node.generics), |this| {
            visit::visit_item_trait(this, node);
        });
    }

    fn visit_expr_const(&mut self, node: &'ast ExprConst) {
        self.feature("inline_const", "inline const", node.const_token.span);
        visit::visit_expr_const(self, node);
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        if let Some(token) = node.asyncness {
            self.feature("async_closure", "async closure", token.span);
        }
        visit::visit_expr_closure(self, node);
    }

    fn visit_expr_binary(&mut self, node: &'ast ExprBinary) {
        if !matches!(node.op, BinOp::And(_)) {
            return visit::visit_expr_binary(self, node);
        }
        // Report a chain once, however many `&&` it has.
        let mut operands = Vec::new();
        and_operands(&node.left, &mut operands);
        and_operands(&node.right, &mut operands);
        let first_let = operands.iter().find_map(|operand| match operand {
            Expr::Let(e) => Some(e.let_token.span),
            _ => None,
        });
        if let Some(span) = first_let {
            self.feature("let_chains", "let chains", span);
        }
        for operand in operands {
            self.visit_expr(operand);
        }
    }
}

/// Limits import chains, which can be cyclic in code that does not compile.
const MAX_IMPORT_CHAIN: usize = 16;

pub(crate) struct NamePath {
    /// Whether the path starts with `::`.
    absolute: bool,
    pub(crate) names: Vec<String>,
}

impl NamePath {
    fn new(path: &Path) -> Self {
        NamePath {
            absolute: path.leading_colon.is_some(),
            names: path.segments.iter().map(|s| name(&s.ident)).collect(),
        }
    }
}

/// Returns whether `path` leads to the same item as `other`, or to a `std` item
/// from `core` or `alloc`, which reached `std` no later.
fn is_same_item(path: &[String], other: &[String]) -> bool {
    path == other
        || path[0] == "std" && STD_CRATES.contains(&other[0].as_str()) && path[1..] == other[1..]
}

fn name(ident: &Ident) -> String {
    ident.unraw().to_string()
}

enum Binding {
    Import(NamePath),
    /// Something that is not part of the standard library.
    Other,
}

/// The type namespace of a module, a block or a list of generic parameters.
/// Functions and variables cannot start a path, so they are left out.
#[derive(Default)]
struct Scope {
    names: HashMap<String, Vec<Binding>>,
    /// Names of removed items that nothing else in this scope has.
    removed: HashMap<String, Vec<Binding>>,
    /// Whether there is a glob import, possibly a removed one.
    has_glob: bool,
}

impl Scope {
    fn new<'a>(items: impl Iterator<Item = &'a Item>) -> Self {
        let mut scope = Scope::default();
        for item in items {
            match item {
                Item::Use(item) => {
                    for import in imports(item) {
                        match import.kind {
                            ImportKind::Name(name) => {
                                scope.add(name, Binding::Import(import.path));
                            }
                            ImportKind::Glob => scope.has_glob = true,
                            ImportKind::Unnamed => {}
                        }
                    }
                }
                Item::ExternCrate(item) => {
                    let ident = item.rename.as_ref().map_or(&item.ident, |(_, i)| i);
                    let path = NamePath {
                        absolute: true,
                        names: vec![name(&item.ident)],
                    };
                    scope.add(name(ident), Binding::Import(path));
                }
                Item::Enum(item) => scope.add(name(&item.ident), Binding::Other),
                Item::Mod(item) => scope.add(name(&item.ident), Binding::Other),
                Item::Struct(item) => scope.add(name(&item.ident), Binding::Other),
                Item::Trait(item) => scope.add(name(&item.ident), Binding::Other),
                Item::TraitAlias(item) => scope.add(name(&item.ident), Binding::Other),
                Item::Type(item) => scope.add(name(&item.ident), Binding::Other),
                Item::Union(item) => scope.add(name(&item.ident), Binding::Other),
                _ => {}
            }
        }
        scope
    }

    /// Adds the names of the items that were removed next to `items`.
    fn with_removed<'a>(
        items: impl Iterator<Item = &'a Item>,
        file: &SourceFile,
        brace: Option<LineColumn>,
    ) -> Self {
        let mut scope = Scope::new(items);
        if let Some(removed) = file.removed.get(&brace) {
            let removed = Scope::new(removed.iter());
            scope.has_glob |= removed.has_glob;
            scope.removed = removed.names;
            // Two items with one name cannot exist in the same build.
            scope
                .removed
                .retain(|name, _| !scope.names.contains_key(name));
        }
        scope
    }

    fn generics(generics: &Generics) -> Self {
        let mut scope = Scope::default();
        for param in &generics.params {
            if let GenericParam::Type(param) = param {
                scope.add(name(&param.ident), Binding::Other);
            }
        }
        scope
    }

    fn add(&mut self, name: String, binding: Binding) {
        self.names.entry(name).or_default().push(binding);
    }
}

pub(crate) struct Import {
    /// The imported path, or the path before `*`.
    pub(crate) path: NamePath,
    pub(crate) kind: ImportKind,
    span: Span,
}

pub(crate) enum ImportKind {
    Name(String),
    Glob,
    /// `as _`
    Unnamed,
}

/// Lists every name that a `use` item imports.
pub(crate) fn imports(item: &ItemUse) -> Vec<Import> {
    let mut imports = Vec::new();
    let absolute = item.leading_colon.is_some();
    collect_imports(&item.tree, absolute, &mut Vec::new(), &mut imports);
    imports
}

fn collect_imports(
    tree: &UseTree,
    absolute: bool,
    prefix: &mut Vec<String>,
    imports: &mut Vec<Import>,
) {
    let (ident, rename) = match tree {
        UseTree::Path(tree) => {
            prefix.push(name(&tree.ident));
            collect_imports(&tree.tree, absolute, prefix, imports);
            prefix.pop();
            return;
        }
        UseTree::Group(tree) => {
            for tree in &tree.items {
                collect_imports(tree, absolute, prefix, imports);
            }
            return;
        }
        UseTree::Glob(tree) => {
            imports.push(Import {
                path: NamePath {
                    absolute,
                    names: prefix.clone(),
                },
                kind: ImportKind::Glob,
                span: tree.star_token.span(),
            });
            return;
        }
        UseTree::Name(tree) => (&tree.ident, None),
        UseTree::Rename(tree) => (&tree.ident, Some(&tree.rename)),
    };
    let mut names = prefix.clone();
    // `use a::{self}` imports `a`.
    if ident != "self" || names.is_empty() {
        names.push(name(ident));
    }
    let imported = rename.map_or_else(|| names[names.len() - 1].clone(), name);
    imports.push(Import {
        path: NamePath { absolute, names },
        kind: if imported == "_" {
            ImportKind::Unnamed
        } else {
            ImportKind::Name(imported)
        },
        span: ident.span(),
    });
}

fn and_operands<'a>(expr: &'a Expr, operands: &mut Vec<&'a Expr>) {
    match expr {
        Expr::Binary(e) if matches!(e.op, BinOp::And(_)) => {
            and_operands(&e.left, operands);
            and_operands(&e.right, operands);
        }
        _ => operands.push(expr),
    }
}

fn returns_impl_trait(output: &ReturnType) -> bool {
    struct Finder(bool);
    impl Visit<'_> for Finder {
        fn visit_type_impl_trait(&mut self, _: &TypeImplTrait) {
            self.0 = true;
        }

        // The length of an array can contain other functions.
        fn visit_expr(&mut self, _: &Expr) {}
    }
    let mut finder = Finder(false);
    finder.visit_return_type(output);
    finder.0
}

/// Returns whether no attribute can be an external macro, which could rewrite
/// the item into something that needs an older version.
fn only_builtin(attrs: &[Attribute]) -> bool {
    const BUILTIN: &[&str] = &[
        "allow",
        "cold",
        "deny",
        "deprecated",
        "diagnostic",
        "doc",
        "expect",
        "forbid",
        "inline",
        "must_use",
        "track_caller",
        "warn",
        "clippy",
        "rustfmt",
    ];
    attrs.iter().all(|attr| {
        let first = attr.path().segments.first();
        first.is_some_and(|s| BUILTIN.iter().any(|name| s.ident == name))
    })
}

//! Collects the source files of a crate by following its `mod` tree.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::mem;
use std::path::{Path, PathBuf};

use proc_macro2::LineColumn;
use proc_macro2::extra::{DelimSpan, invalidate_current_thread_spans};
use syn::ext::IdentExt;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, Block, Expr, ExprArray, ExprCall, ExprClosure, ExprMatch, ExprMethodCall,
    ExprStruct, ExprTuple, FieldsNamed, FieldsUnnamed, FnArg, ForeignItem, GenericParam, Generics,
    ImplItem, Item, ItemEnum, ItemExternCrate, ItemForeignMod, ItemImpl, ItemMod, ItemTrait,
    ItemUse, Lit, Meta, Pat, PatStruct, Signature, Stmt, Token, TraitItem, TypeFnPtr,
};

use crate::rules::{ImportKind, imports, renamed_std_crates};

/// What the walk has to know about a package.
#[derive(Debug, Default)]
pub struct SourcePackage {
    /// Root source files of the libraries, binaries and build scripts.
    pub targets: Vec<PathBuf>,
    /// Whether a target uses edition 2015.
    pub edition_2015: bool,
    /// Names among `std`, `core` and `alloc` that `Cargo.toml` gives to another
    /// crate.
    pub renamed_crates: Vec<String>,
    /// Other names that `Cargo.toml` gives to the `rustversion` crate.
    pub rustversion_crates: Vec<String>,
}

pub struct SourceFile {
    pub path: PathBuf,
    /// The parsed file without cfg-gated nodes and test functions.
    pub ast: syn::File,
    /// The gated items that were removed from each module and block.
    pub removed: RemovedItems,
    /// Whether the package uses edition 2015.
    pub edition_2015: bool,
}

/// Lists items by the position of the opening brace around them, which is `None`
/// for the file itself.
pub type RemovedItems = HashMap<Option<LineColumn>, Vec<Item>>;

pub(crate) fn brace_position(brace: &DelimSpan) -> Option<LineColumn> {
    Some(brace.open().start())
}

/// Names among `std`, `core` and `alloc` that may refer to something else in a
/// package.
pub struct HiddenCrates {
    pub renamed: Vec<String>,
    /// Those that may do so where a glob import is in scope.
    pub glob: Vec<String>,
}

/// What a walk leaves out.
#[derive(Default)]
pub struct Skipped {
    /// Number of removed nodes and files that were behind `cfg`, `cfg_attr` or an
    /// attribute of the `rustversion` crate.
    pub cfg: usize,
    pub warnings: Vec<String>,
}

/// Parses the crate root files of `package` and every module file they declare,
/// and passes them to `on_file` one by one. Large packages need a lot of memory
/// if it keeps them. Their spans are only valid during the call.
///
/// The returned names are known only after the last file. `seen` has the files
/// that other packages have already passed on.
///
/// Files that cannot be found, read or parsed produce a warning.
pub fn walk(
    package: &SourcePackage,
    seen: &mut HashSet<PathBuf>,
    skipped: &mut Skipped,
    mut on_file: impl FnMut(SourceFile),
) -> HiddenCrates {
    let mut renamed_crates = package.renamed_crates.clone();
    // Crates often have their own `alloc` module, so any glob may bring it in. The
    // others only count if a module of this package has such an item.
    let mut glob_crates = vec!["alloc".to_string()];
    let mut queue: VecDeque<ModuleFile> = package
        .targets
        .iter()
        .map(|root| ModuleFile::new(root.clone(), None))
        .collect();

    while let Some(ModuleFile { path, scope }) = queue.pop_front() {
        // Otherwise, the source of every file stays in memory for its spans.
        invalidate_current_thread_spans();
        if !seen.insert(fs::canonicalize(&path).unwrap_or_else(|_| path.clone())) {
            continue;
        }
        let parsed = fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|source| syn::parse_file(&source).map_err(|e| e.to_string()));
        let mut ast = match parsed {
            Ok(ast) => ast,
            Err(error) => {
                skipped
                    .warnings
                    .push(format!("skipped {}: {error}", path.display()));
                continue;
            }
        };
        find_glob_crates(&ast.items, &mut glob_crates);
        if ast.attrs.iter().any(|attr| gates_file(&attr.meta)) {
            skipped.cfg += 1;
            continue;
        }

        // `extern crate std as core;` in the crate root changes what `core` means
        // in every file. In edition 2015, every item there does that. Gated items
        // matter too.
        let every_item = package.edition_2015 && package.targets.contains(&path);
        renamed_crates.extend(renamed_std_crates(
            ast.items
                .iter()
                .filter(|item| every_item || matches!(item, Item::ExternCrate(_))),
        ));

        let mut cleaner = Cleaner {
            path: &path,
            scope,
            rustversion: RustversionNames::find(&ast, &package.rustversion_crates),
            skipped_cfg: 0,
            removed: RemovedItems::new(),
            modules: Vec::new(),
            warnings: Vec::new(),
        };
        cleaner.visit_file_mut(&mut ast);
        skipped.cfg += cleaner.skipped_cfg;
        skipped.warnings.append(&mut cleaner.warnings);
        queue.extend(cleaner.modules);
        on_file(SourceFile {
            removed: cleaner.removed,
            edition_2015: package.edition_2015,
            path,
            ast,
        });
    }
    renamed_crates.sort();
    renamed_crates.dedup();
    HiddenCrates {
        renamed: renamed_crates,
        glob: glob_crates,
    }
}

/// Adds the names of standard library crates that a module among `items`, at any
/// depth, gives to something else. Gated items count too.
fn find_glob_crates(items: &[Item], names: &mut Vec<String>) {
    names.extend(renamed_std_crates(items.iter()));
    for item in items {
        let Item::Mod(module) = item else {
            continue;
        };
        if let Some((_, items)) = &module.content {
            find_glob_crates(items, names);
        }
    }
}

struct ModuleFile {
    path: PathBuf,
    scope: Scope,
}

impl ModuleFile {
    /// `subdir` is the module name for a `name.rs` file, whose child modules
    /// live in `name/`. It is `None` for crate roots, `mod.rs` and `#[path]`
    /// files, whose child modules live next to them.
    fn new(path: PathBuf, subdir: Option<String>) -> Self {
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        ModuleFile {
            path,
            scope: Scope { dir, subdir },
        }
    }
}

/// Where `mod` declarations are looked up.
#[derive(Clone)]
struct Scope {
    /// Base directory for `#[path]`.
    dir: PathBuf,
    /// Extra directory for modules without `#[path]`.
    subdir: Option<String>,
}

impl Scope {
    fn module_dir(&self) -> PathBuf {
        match &self.subdir {
            Some(subdir) => self.dir.join(subdir),
            None => self.dir.clone(),
        }
    }
}

/// The names in a file that refer to the `rustversion` crate and its macros.
struct RustversionNames {
    crates: HashSet<String>,
    macros: HashSet<String>,
}

impl RustversionNames {
    fn find(file: &syn::File, renamed: &[String]) -> Self {
        /// Lists the imports at any depth.
        #[derive(Default)]
        struct Finder(Vec<(Vec<String>, ImportKind)>);

        impl Visit<'_> for Finder {
            fn visit_item_use(&mut self, node: &ItemUse) {
                let imports = imports(node).into_iter();
                self.0.extend(imports.map(|i| (i.path.names, i.kind)));
            }

            fn visit_item_extern_crate(&mut self, node: &ItemExternCrate) {
                if let Some((_, name)) = &node.rename {
                    let kind = ImportKind::Name(name.to_string());
                    self.0.push((vec![node.ident.to_string()], kind));
                }
            }
        }

        let mut finder = Finder::default();
        visit::visit_file(&mut finder, file);

        let mut names = RustversionNames {
            crates: renamed.iter().cloned().collect(),
            macros: HashSet::new(),
        };
        names.crates.insert("rustversion".to_string());
        // An import can use the name of a later one.
        let mut changed = true;
        while changed {
            changed = false;
            for (path, kind) in &finder.0 {
                let is_crate = path.first().is_some_and(|name| names.crates.contains(name));
                changed |= match (&path[..], kind) {
                    ([_], ImportKind::Name(name)) if is_crate => names.crates.insert(name.clone()),
                    ([_, _], ImportKind::Name(name)) if is_crate => {
                        names.macros.insert(name.clone())
                    }
                    ([_], ImportKind::Glob) if is_crate => {
                        let before = names.macros.len();
                        names.macros.extend(RUSTVERSION_MACROS.map(String::from));
                        names.macros.len() > before
                    }
                    _ => false,
                };
            }
        }
        names
    }

    fn contain(&self, attr: &Attribute) -> bool {
        let mut segments = attr.path().segments.iter().map(|s| s.ident.to_string());
        match (segments.next(), segments.next()) {
            (Some(name), None) => self.macros.contains(&name),
            (Some(name), Some(_)) => self.crates.contains(&name),
            _ => false,
        }
    }
}

const RUSTVERSION_MACROS: [&str; 9] = [
    "stable", "beta", "nightly", "since", "before", "not", "any", "all", "attr",
];

/// Removes gated nodes and collects the module files that remain declared.
struct Cleaner<'a> {
    path: &'a Path,
    scope: Scope,
    rustversion: RustversionNames,
    skipped_cfg: usize,
    removed: RemovedItems,
    modules: Vec<ModuleFile>,
    warnings: Vec<String>,
}

impl Cleaner<'_> {
    fn is_gated(&self, attrs: &[Attribute]) -> bool {
        attrs.iter().any(|attr| {
            attr.path().is_ident("cfg")
                || attr.path().is_ident("cfg_attr")
                || self.rustversion.contain(attr)
        })
    }

    /// `syn` attaches the attributes of `#[cfg(x)] a = b` to `a`, so this also
    /// looks at the leftmost operand.
    fn is_gated_expr(&self, expr: &Expr) -> bool {
        let leftmost = match expr {
            Expr::Assign(e) => Some(&e.left),
            Expr::Binary(e) => Some(&e.left),
            Expr::Cast(e) => Some(&e.expr),
            Expr::Range(e) => e.start.as_ref(),
            _ => None,
        };
        self.is_gated(expr_attrs(expr)) || leftmost.is_some_and(|e| self.is_gated_expr(e))
    }

    /// Returns whether a node with these attributes stays, counting it if not.
    fn keep(&mut self, attrs: &[Attribute]) -> bool {
        let gated = self.is_gated(attrs);
        self.skipped_cfg += usize::from(gated);
        !gated
    }

    fn keep_expr(&mut self, expr: &Expr) -> bool {
        let gated = self.is_gated_expr(expr);
        self.skipped_cfg += usize::from(gated);
        !gated
    }

    /// `scope` is the position of the brace around the item.
    fn keep_item(&mut self, item: &Item, scope: Option<LineColumn>) -> bool {
        if !self.keep(item_attrs(item)) {
            self.removed.entry(scope).or_default().push(item.clone());
            return false;
        }
        !matches!(item, Item::Fn(f) if is_test(&f.attrs))
    }

    fn keep_stmt(&mut self, stmt: &Stmt, scope: Option<LineColumn>) -> bool {
        match stmt {
            Stmt::Local(local) => self.keep(&local.attrs),
            Stmt::Item(item) => self.keep_item(item, scope),
            Stmt::Expr(expr, _) => self.keep_expr(expr),
            Stmt::Macro(mac) => self.keep(&mac.attrs),
        }
    }

    fn retain_exprs<P: Default>(&mut self, exprs: &mut Punctuated<Expr, P>) {
        retain(exprs, |expr| self.keep_expr(expr));
    }
}

impl VisitMut for Cleaner<'_> {
    fn visit_file_mut(&mut self, node: &mut syn::File) {
        node.items.retain(|item| self.keep_item(item, None));
        visit_mut::visit_file_mut(self, node);
    }

    fn visit_item_mod_mut(&mut self, node: &mut ItemMod) {
        let name = node.ident.unraw().to_string();
        let path_attr = path_attr(&node.attrs);

        if let Some((brace, items)) = &mut node.content {
            let scope = brace_position(&brace.span);
            items.retain(|item| self.keep_item(item, scope));
            let dir = match path_attr {
                Some(path) => self.scope.dir.join(path),
                None => self.scope.module_dir().join(name),
            };
            let outer = mem::replace(&mut self.scope, Scope { dir, subdir: None });
            visit_mut::visit_item_mod_mut(self, node);
            self.scope = outer;
            return;
        }

        if let Some(path) = path_attr {
            let path = self.scope.dir.join(path);
            self.modules.push(ModuleFile::new(path, None));
            return;
        }
        let dir = self.scope.module_dir();
        let file = dir.join(format!("{name}.rs"));
        let mod_rs = dir.join(&name).join("mod.rs");
        // rustc rejects a module that has both files.
        match (file.is_file(), mod_rs.is_file()) {
            (true, false) => self.modules.push(ModuleFile::new(file, Some(name))),
            (false, true) => self.modules.push(ModuleFile::new(mod_rs, None)),
            (found, _) => self.warnings.push(format!(
                "skipped module `{name}` declared in {}: {}",
                self.path.display(),
                if found {
                    "ambiguous file"
                } else {
                    "file not found"
                },
            )),
        }
    }

    fn visit_block_mut(&mut self, node: &mut Block) {
        let scope = brace_position(&node.brace_token.span);
        node.stmts.retain(|stmt| self.keep_stmt(stmt, scope));
        visit_mut::visit_block_mut(self, node);
    }

    fn visit_item_impl_mut(&mut self, node: &mut ItemImpl) {
        node.items.retain(|item| self.keep(impl_item_attrs(item)));
        visit_mut::visit_item_impl_mut(self, node);
    }

    fn visit_item_trait_mut(&mut self, node: &mut ItemTrait) {
        node.items.retain(|item| self.keep(trait_item_attrs(item)));
        visit_mut::visit_item_trait_mut(self, node);
    }

    fn visit_item_foreign_mod_mut(&mut self, node: &mut ItemForeignMod) {
        node.items
            .retain(|item| self.keep(foreign_item_attrs(item)));
        visit_mut::visit_item_foreign_mod_mut(self, node);
    }

    fn visit_item_enum_mut(&mut self, node: &mut ItemEnum) {
        retain(&mut node.variants, |variant| self.keep(&variant.attrs));
        visit_mut::visit_item_enum_mut(self, node);
    }

    fn visit_fields_named_mut(&mut self, node: &mut FieldsNamed) {
        retain(&mut node.named, |field| self.keep(&field.attrs));
        visit_mut::visit_fields_named_mut(self, node);
    }

    fn visit_fields_unnamed_mut(&mut self, node: &mut FieldsUnnamed) {
        retain(&mut node.unnamed, |field| self.keep(&field.attrs));
        visit_mut::visit_fields_unnamed_mut(self, node);
    }

    fn visit_generics_mut(&mut self, node: &mut Generics) {
        retain(&mut node.params, |param| {
            self.keep(match param {
                GenericParam::Lifetime(p) => &p.attrs,
                GenericParam::Type(p) => &p.attrs,
                GenericParam::Const(p) => &p.attrs,
            })
        });
        visit_mut::visit_generics_mut(self, node);
    }

    fn visit_signature_mut(&mut self, node: &mut Signature) {
        retain(&mut node.inputs, |input| {
            self.keep(match input {
                FnArg::Receiver(arg) => &arg.attrs,
                FnArg::Typed(arg) => &arg.attrs,
            })
        });
        visit_mut::visit_signature_mut(self, node);
    }

    fn visit_type_fn_ptr_mut(&mut self, node: &mut TypeFnPtr) {
        retain(&mut node.inputs, |input| self.keep(&input.attrs));
        visit_mut::visit_type_fn_ptr_mut(self, node);
    }

    fn visit_pat_struct_mut(&mut self, node: &mut PatStruct) {
        retain(&mut node.fields, |field| self.keep(&field.attrs));
        visit_mut::visit_pat_struct_mut(self, node);
    }

    fn visit_expr_closure_mut(&mut self, node: &mut ExprClosure) {
        retain(&mut node.inputs, |input| self.keep(pat_attrs(input)));
        visit_mut::visit_expr_closure_mut(self, node);
    }

    fn visit_expr_match_mut(&mut self, node: &mut ExprMatch) {
        node.arms.retain(|arm| self.keep(&arm.attrs));
        visit_mut::visit_expr_match_mut(self, node);
    }

    fn visit_expr_struct_mut(&mut self, node: &mut ExprStruct) {
        retain(&mut node.fields, |field| self.keep(&field.attrs));
        visit_mut::visit_expr_struct_mut(self, node);
    }

    fn visit_expr_array_mut(&mut self, node: &mut ExprArray) {
        self.retain_exprs(&mut node.elems);
        visit_mut::visit_expr_array_mut(self, node);
    }

    fn visit_expr_tuple_mut(&mut self, node: &mut ExprTuple) {
        self.retain_exprs(&mut node.elems);
        visit_mut::visit_expr_tuple_mut(self, node);
    }

    fn visit_expr_call_mut(&mut self, node: &mut ExprCall) {
        self.retain_exprs(&mut node.args);
        visit_mut::visit_expr_call_mut(self, node);
    }

    fn visit_expr_method_call_mut(&mut self, node: &mut ExprMethodCall) {
        self.retain_exprs(&mut node.args);
        visit_mut::visit_expr_method_call_mut(self, node);
    }
}

fn retain<T, P: Default>(list: &mut Punctuated<T, P>, mut keep: impl FnMut(&T) -> bool) {
    *list = mem::take(list)
        .into_pairs()
        .filter(|pair| keep(pair.value()))
        .collect();
}

/// Returns whether an inner attribute can remove the whole file. A `cfg_attr`
/// usually adds something else, such as `feature` or `doc(cfg(..))`.
fn gates_file(meta: &Meta) -> bool {
    match meta {
        Meta::List(list) if list.path.is_ident("cfg_attr") => list
            .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            // The first one is the condition.
            .map_or(true, |metas| metas.iter().skip(1).any(gates_file)),
        _ => meta.path().is_ident("cfg"),
    }
}

/// Matches `#[test]`, `#[bench]` and external ones such as `#[tokio::test]`.
fn is_test(attrs: &[Attribute]) -> bool {
    attrs
        .iter()
        .filter_map(|attr| attr.path().segments.last())
        .any(|name| name.ident == "test" || name.ident == "bench")
}

/// Returns the value of `#[path = "..."]`.
fn path_attr(attrs: &[Attribute]) -> Option<String> {
    attrs.iter().find_map(|attr| match &attr.meta {
        Meta::NameValue(meta) if meta.path.is_ident("path") => match &meta.value {
            Expr::Lit(value) => match &value.lit {
                Lit::Str(path) => Some(path.value()),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    })
}

/// Defines a function that returns the attributes of a `syn` enum's variants.
macro_rules! attrs_fn {
    ($name:ident, $ty:ident: $($variant:ident)*) => {
        fn $name(node: &$ty) -> &[Attribute] {
            match node {
                $($ty::$variant(node) => &node.attrs,)*
                _ => &[],
            }
        }
    };
}

attrs_fn!(item_attrs, Item: Const Enum ExternCrate Fn ForeignMod Impl Macro Mod Static Struct Trait
    TraitAlias Type Union Use);
attrs_fn!(impl_item_attrs, ImplItem: Const Fn Type Macro);
attrs_fn!(trait_item_attrs, TraitItem: Const Fn Type Macro);
attrs_fn!(foreign_item_attrs, ForeignItem: Fn Static Type Macro);
attrs_fn!(expr_attrs, Expr: Array Assign Async Await Binary Block Break Call Cast Closure Const
    Continue Field ForLoop Group If Index Infer Let Lit Loop Macro Match MethodCall Paren Path Range
    RawAddr Reference Repeat Return Struct Try TryBlock Tuple Unary Unsafe While Yield);
attrs_fn!(pat_attrs, Pat: Const Guard Ident Lit Macro Or Paren Path Range Reference Rest Slice Struct
    Tuple TupleStruct Type Wild);

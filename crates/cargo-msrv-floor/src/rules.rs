//! Finds syntax that needs a minimum Rust version.

use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Attribute, BinOp, Expr, ExprBinary, ExprClosure, ExprConst, ItemTrait, Local, ReturnType,
    TraitItem, TypeImplTrait,
};

use crate::walk::SourceFile;
use crate::{Finding, Location, Table};

/// Table names of the language features that `scan` can detect.
pub const RULES: &[&str] = &[
    "let_else",
    "generic_associated_types",
    "async_fn_in_trait",
    "return_position_impl_trait_in_trait",
    "inline_const",
    "async_closure",
    "let_chains",
];

/// Reports everything in `file` that has a version in `table`.
pub fn scan(file: &SourceFile, table: &Table) -> Vec<Finding> {
    let mut scanner = Scanner {
        file,
        table,
        findings: Vec::new(),
    };
    scanner.visit_file(&file.ast);
    scanner.findings
}

struct Scanner<'a> {
    file: &'a SourceFile,
    table: &'a Table,
    findings: Vec<Finding>,
}

impl Scanner<'_> {
    /// Reports a language feature, unless the table does not know it.
    fn feature(&mut self, name: &str, label: &str, span: Span) {
        if let Some(version) = self.table.features.get(name) {
            self.findings.push(Finding {
                version: version.clone(),
                label: label.to_string(),
                location: Location {
                    file: self.file.path.clone(),
                    line: u32::try_from(span.start().line).ok(),
                },
            });
        }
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

impl<'ast> Visit<'ast> for Scanner<'_> {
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
        visit::visit_item_trait(self, node);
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

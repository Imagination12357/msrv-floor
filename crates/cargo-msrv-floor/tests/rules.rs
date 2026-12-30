use std::path::PathBuf;

use cargo_msrv_floor::rules::{RULES, scan};
use cargo_msrv_floor::walk::SourceFile;
use cargo_msrv_floor::{Finding, Table, Version};

const TABLE: &str = r#"
    rust = "1.99.0"
    feature = [
        { name = "let_else", version = "1.65.0" },
        { name = "generic_associated_types", version = "1.65.0" },
        { name = "async_fn_in_trait", version = "1.75.0" },
        { name = "return_position_impl_trait_in_trait", version = "1.75.0" },
        { name = "inline_const", version = "1.79.0" },
        { name = "async_closure", version = "1.85.0" },
        { name = "let_chains", version = "1.88.0" },
    ]
"#;

fn scan_with(table: &str, source: &str) -> Vec<Finding> {
    let file = SourceFile {
        path: PathBuf::from("lib.rs"),
        ast: syn::parse_file(source).unwrap(),
    };
    scan(&file, &Table::parse(table).unwrap())
}

/// Returns `(label, version, line)` of every finding.
fn summary(findings: &[Finding]) -> Vec<(&str, Version, u32)> {
    findings
        .iter()
        .map(|f| {
            assert_eq!(f.location.file, PathBuf::from("lib.rs"));
            (
                f.label.as_str(),
                f.version.clone(),
                f.location.line.unwrap(),
            )
        })
        .collect()
}

macro_rules! sample {
    ($name:literal) => {
        ($name, include_str!(concat!("samples/", $name, ".rs")))
    };
}

#[test]
fn detects_each_rule() {
    let samples = [
        (sample!("let_else"), "let-else", 65, 2),
        (
            sample!("generic_associated_types"),
            "generic associated types",
            65,
            2,
        ),
        (sample!("async_fn_in_trait"), "async fn in trait", 75, 4),
        (
            sample!("return_position_impl_trait_in_trait"),
            "impl Trait in trait return",
            75,
            2,
        ),
        (sample!("inline_const"), "inline const", 79, 2),
        (sample!("async_closure"), "async closure", 85, 2),
        (sample!("let_chains"), "let chains", 88, 2),
    ];
    for ((name, source), label, minor, line) in &samples {
        assert_eq!(
            summary(&scan_with(TABLE, source)),
            [(*label, Version::new(1, *minor, 0), *line)],
            "{name}"
        );
    }
    let names: Vec<&str> = samples.iter().map(|((name, _), ..)| *name).collect();
    assert_eq!(names, RULES, "every rule needs a sample");
}

#[test]
fn ignores_near_misses() {
    for source in [
        "fn f() { let x = if a { 1 } else { 2 }; }",
        "trait T { type A; }",
        "async fn f() {} trait T { fn f(); } impl S { async fn f() {} }",
        "trait T { fn f(x: impl Copy) -> Box<dyn Copy>; } fn f() -> impl Copy {}",
        "const X: u8 = { 1 }; const fn f() {} fn g() { const Y: u8 = 1; }",
        "fn f() { async { || 1 }; }",
        "fn f() { if a && b {} if let Some(x) = y {} if let A = (a && b) {} }",
    ] {
        assert!(scan_with(TABLE, source).is_empty(), "{source}");
    }
}

#[test]
fn ignores_traits_with_external_attributes() {
    for source in [
        "#[async_trait] trait T { async fn f(&self); fn g() -> impl Copy; }",
        "#[async_trait::async_trait(?Send)] pub trait T { async fn f(&self); }",
        "trait T { #[external] async fn f(&self); #[external] fn g() -> impl Copy; }",
        "#[nougat::gat] trait T { type A<'a>; } trait U { #[external] type A<'a>; }",
    ] {
        assert!(scan_with(TABLE, source).is_empty(), "{source}");
    }
    // The body of a default method is still checked.
    let source = "#[async_trait] trait T { async fn f() { let Some(x) = y else { return }; } }";
    assert_eq!(scan_with(TABLE, source).len(), 1);
}

#[test]
fn ignores_feature_missing_from_table() {
    let source = "fn f() { let Some(x) = y else { return }; }";
    assert!(scan_with(r#"rust = "1.99.0""#, source).is_empty());
}

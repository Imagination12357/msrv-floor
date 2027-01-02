use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use semver::Version;

use crate::analysis::{Finding, Table};
use crate::rules::{RULES, keep_certain, scan};
use crate::walk::{HiddenCrates, RemovedItems, Skipped, SourceFile, SourcePackage, walk};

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
    scan_hidden(table, source, &[])
}

/// Scans a file of a package where `renamed` are not the real crates.
fn scan_hidden(table: &str, source: &str, renamed: &[&str]) -> Vec<Finding> {
    let file = SourceFile {
        path: PathBuf::from("lib.rs"),
        ast: syn::parse_file(source).unwrap(),
        removed: RemovedItems::new(),
        edition_2015: false,
    };
    let hidden = HiddenCrates {
        renamed: renamed.iter().map(|name| name.to_string()).collect(),
        glob: vec!["alloc".to_string()],
    };
    keep_certain(scan(&file, &Table::parse(table).unwrap()), &hidden)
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
        (
            $name,
            include_str!(concat!("../../tests/samples/", $name, ".rs")),
        )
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
        "trait T { fn f() -> [u8; { fn g(_: impl Copy) {} 1 }]; }",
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

const APIS: &str = r#"
    rust = "1.99.0"
    api = [
        { path = "std::sync::LazyLock", version = "1.80.0" },
        { path = "std::sync::LazyLock::new", version = "1.80.0" },
        { path = "std::sync::LazyLock::get", version = "1.94.0" },
        { path = "std::thread", version = "1.0.0" },
        { path = "std::thread::scope", version = "1.63.0" },
        { path = "alloc::sync::LazyLock", version = "1.80.0" },
        { path = "core::error", version = "1.81.0" },
    ]
"#;

/// Checks the `(label, line)` of every finding.
#[track_caller]
fn assert_apis(source: &str, expected: &[(&str, u32)]) {
    let findings = scan_with(APIS, source);
    let actual: Vec<_> = summary(&findings)
        .into_iter()
        .map(|(label, _, line)| (label, line))
        .collect();
    assert_eq!(actual, expected, "{source}");
}

const LAZY: &str = "std::sync::LazyLock";

#[test]
fn matches_full_path() {
    // The shortest path wins when versions are equal.
    assert_apis("fn f() {\n std::sync::LazyLock::new(g); }", &[(LAZY, 2)]);
    assert_apis("type A = ::std::sync::LazyLock<u8>;", &[(LAZY, 1)]);
    assert_apis("impl core::error::Error for S {}", &[("core::error", 1)]);
    let findings = scan_with(APIS, "fn f() { std::sync::LazyLock::get(x); }");
    assert_eq!(
        summary(&findings),
        [("std::sync::LazyLock::get", Version::new(1, 94, 0), 1)]
    );
}

/// The real table has no associated functions, because an extension trait may
/// provide one with the same name on an older Rust.
#[test]
fn reports_only_type_of_associated_function() {
    let table = r#"
        rust = "1.99.0"
        api = [{ path = "std::ptr::NonNull", version = "1.25.0" }]
    "#;
    let source = "use std::ptr::NonNull;\nfn f() { NonNull::slice_from_raw_parts(p, 1); }";
    let expected = |line| ("std::ptr::NonNull", Version::new(1, 25, 0), line);
    assert_eq!(
        summary(&scan_with(table, source)),
        [expected(1), expected(2)]
    );
}

/// They say nothing about the floor.
#[test]
fn ignores_apis_of_the_first_version() {
    assert_apis("use std::thread;", &[]);
    assert_apis(
        "fn f() { std::thread::scope(g); }",
        &[("std::thread::scope", 1)],
    );
}

#[test]
fn matches_through_use_alias() {
    assert_apis(
        "use std::sync::LazyLock as L;\nfn f() { L::new(g); }",
        &[(LAZY, 1), (LAZY, 2)],
    );
    assert_apis(
        "fn f() { sync::LazyLock::new(g); }\nuse std::sync;",
        &[(LAZY, 1)],
    );
    assert_apis(
        "use std::{fmt,\n sync::{self, LazyLock as L}};\ntype A = L<sync::LazyLock<u8>>;",
        &[(LAZY, 2), (LAZY, 3), (LAZY, 3)],
    );
    assert_apis(
        "use std as s; use s::sync as t; type A = t::LazyLock<u8>;",
        &[(LAZY, 1)],
    );
    assert_apis(
        "extern crate alloc; extern crate std as s; type A = (alloc::sync::LazyLock, s::sync::LazyLock);",
        &[("alloc::sync::LazyLock", 1), (LAZY, 1)],
    );
}

#[test]
fn counts_unused_import() {
    assert_apis("use std::sync::LazyLock;", &[(LAZY, 1)]);
    assert_apis("pub use std::sync::LazyLock as _;", &[(LAZY, 1)]);
}

#[test]
fn ignores_local_definition() {
    assert_apis("struct LazyLock; type A = LazyLock;", &[]);
    assert_apis("use std::sync; mod m { type A = sync::LazyLock; }", &[]);
    assert_apis(
        "use std::sync; fn f() { mod sync {} sync::LazyLock::new(g); }",
        &[],
    );
    assert_apis(
        "use std::sync; fn f<sync>() { sync::LazyLock::new(g); }",
        &[],
    );
    assert_apis(
        "use std::sync; impl<sync> S { fn f() { sync::LazyLock::new(g); } }",
        &[],
    );
    // Functions and variables live in another namespace.
    assert_apis(
        "use std::sync; fn sync() { let sync = 1; sync::LazyLock::new(g); }",
        &[(LAZY, 1)],
    );
}

#[test]
fn ignores_local_std_module() {
    assert_apis(
        "mod std { pub mod sync { pub struct LazyLock; } } type A = std::sync::LazyLock;",
        &[],
    );
    assert_apis("mod std; use std::sync::LazyLock;", &[]);
    assert_apis("use core2 as core; type A = core::error::Error;", &[]);
    // `::std` is always the real crate, and child modules do not inherit names.
    assert_apis("mod std; use ::std::sync::LazyLock;", &[(LAZY, 1)]);
    assert_apis("mod std; mod m { use std::sync::LazyLock; }", &[(LAZY, 1)]);
}

#[test]
fn ignores_crate_import() {
    assert_apis(
        "use crate::x::LazyLock; fn f() { LazyLock::new(g); crate::std::sync::LazyLock; }",
        &[],
    );
    assert_apis("use self::std::sync::LazyLock;", &[]);
    assert_apis("use super::std::sync::LazyLock;", &[]);
    // A local import hides the outer one, only inside its block.
    assert_apis(
        "use std::sync;\nfn f() { use loom::sync; sync::LazyLock::new(g); }\nfn h() { sync::LazyLock::new(g); }",
        &[(LAZY, 3)],
    );
}

#[test]
fn resolves_block_scopes() {
    assert_apis(
        "fn f() {\n { sync::LazyLock::new(g); }\n use std::sync; }\nfn h() { sync::LazyLock::new(g); }",
        &[(LAZY, 2)],
    );
}

#[test]
fn ignores_glob_and_method() {
    assert_apis(
        "use std::sync::*; fn f() { LazyLock::new(g); x.get(); }",
        &[],
    );
    // The module of a glob is still named.
    assert_apis("use core::error::*;", &[("core::error", 1)]);
    // A glob in a block may hide an outer import.
    assert_apis(
        "use std::sync; fn f() { use x::*; sync::LazyLock::new(g); }",
        &[],
    );
    // `alloc` is a common module name, so a glob may bring in another one.
    assert_apis("use super::*; type A = alloc::sync::LazyLock;", &[]);
    assert_apis("use super::*; type A = std::sync::LazyLock;", &[(LAZY, 1)]);
}

#[test]
fn ignores_conflicting_and_cyclic_imports() {
    assert_apis("use std::sync; use x::sync; type A = sync::LazyLock;", &[]);
    assert_apis("use a::b as c; use c::d as a; type A = a::B;", &[]);
}

#[test]
fn ignores_attributes() {
    assert_apis("#[core::error::x] fn f() {}", &[]);
}

#[test]
fn ignores_renamed_std_crate() {
    let source = "type A = (core::error::Error, ::core::error::Error, std::sync::LazyLock);";
    let findings = scan_hidden(APIS, source, &["core"]);
    assert_eq!(summary(&findings), [(LAZY, Version::new(1, 80, 0), 1)]);
}

/// Checks the `(label, line)` of every finding in a package with these files.
/// The first file is the crate root.
#[track_caller]
fn assert_package(edition_2015: bool, files: &[(&str, &str)], expected: &[(&str, u32)]) {
    assert_targets(edition_2015, &files[..1], &files[1..], expected);
}

/// The same for a package with several crate roots.
#[track_caller]
fn assert_targets(
    edition_2015: bool,
    targets: &[(&str, &str)],
    modules: &[(&str, &str)],
    expected: &[(&str, u32)],
) {
    let dir = tempfile::tempdir().unwrap();
    for (path, source) in targets.iter().chain(modules) {
        fs::write(dir.path().join(path), source).unwrap();
    }
    let package = SourcePackage {
        targets: targets.iter().map(|(p, _)| dir.path().join(p)).collect(),
        edition_2015,
        ..SourcePackage::default()
    };
    let table = Table::parse(APIS).unwrap();
    let mut findings = Vec::new();
    let mut skipped = Skipped::default();
    let hidden = walk(&package, &mut HashSet::new(), &mut skipped, |file| {
        findings.extend(scan(&file, &table));
    });
    assert!(skipped.warnings.is_empty(), "{:?}", skipped.warnings);
    let findings = keep_certain(findings, &hidden);
    let actual: Vec<_> = findings
        .iter()
        .map(|f| (f.label.as_str(), f.location.line.unwrap()))
        .collect();
    assert_eq!(actual, expected, "{targets:?} {modules:?}");
}

#[test]
fn drops_findings_when_a_later_file_hides_the_name() {
    let root = "mod a; use a::*; type T = core::error::Error;";
    for (module, expected) in [
        ("pub mod core {}", &[][..]),
        ("pub mod other {}", &[("core::error", 1)]),
    ] {
        assert_package(false, &[("lib.rs", root), ("a.rs", module)], expected);
    }

    let lib = ("lib.rs", "type T = core::error::Error;");
    for (build, expected) in [
        ("extern crate other as core;", &[][..]),
        ("extern crate other;", &[("core::error", 1)]),
    ] {
        assert_targets(false, &[lib, ("build.rs", build)], &[], expected);
    }
}

/// The names in one path say nothing about another path of the same file.
#[test]
fn records_only_the_assumptions_of_a_path() {
    for source in [
        "type T = (core::error::Error, std::sync::LazyLock);",
        "type T = (std::sync::LazyLock, core::error::Error);",
        "use core::error::Error; type T = std::sync::LazyLock;",
    ] {
        let findings = scan_hidden(APIS, source, &["core"]);
        assert_eq!(summary(&findings), [(LAZY, Version::new(1, 80, 0), 1)]);
    }
    // Language features do not depend on names.
    let source = "fn f() { let Some(_) = core::x() else { return }; }";
    assert_eq!(scan_hidden(TABLE, source, &["core", "std"]).len(), 1);
}

/// A glob can only bring in a module called `std` if the package has one.
#[test]
fn ignores_std_behind_a_glob_if_the_package_defines_one() {
    let user = "use crate::shim::*; type A = std::sync::LazyLock;";
    for shim in [
        "mod shim { pub mod std {} } mod a;",
        "mod shim { #[cfg(x)] pub use poly as std; } mod a;",
        "#[cfg(x)] mod shim { mod inner { pub mod std {} } } mod a;",
    ] {
        assert_package(false, &[("lib.rs", shim), ("a.rs", user)], &[]);
        // Without a glob, or for another crate, the module changes nothing.
        let other =
            "use std::sync::LazyLock;\nmod m { use x::*; impl core::error::Error for S {} }";
        assert_package(
            false,
            &[("lib.rs", shim), ("a.rs", other)],
            &[(LAZY, 1), ("core::error", 2)],
        );
    }
    let same = "mod shim { pub use core as std; } mod a;";
    assert_package(false, &[("lib.rs", same), ("a.rs", user)], &[(LAZY, 1)]);
}

/// Removed items may exist in another build, so their names are unknown.
#[test]
fn ignores_names_of_removed_items() {
    for source in [
        "use std::sync as api; fn f() { #[cfg(x)] use crate::poly as api; api::LazyLock::new(g); }",
        "use std::sync; fn f() { #[rustversion::before(1.80)] mod sync {} sync::LazyLock::new(g); }",
        "use std::sync; fn f() { #[cfg(x)] use poly::*; sync::LazyLock::new(g); }",
        "use std::sync; fn f() { #[cfg(x)] use poly::sync; { sync::LazyLock::new(g); } }",
        "#[cfg(x)] use poly::*; type A = alloc::sync::LazyLock;",
        "#[cfg(x)] use crate::poly as core; impl core::error::Error for S {}",
        "mod m { #[cfg(x)] pub mod alloc {} type A = alloc::sync::LazyLock; }",
        "fn f() { #[cfg(x)] use poly::{core, std}; std::sync::LazyLock::new(g); }",
        "#[cfg(x)] use std::alloc; type A = alloc::sync::LazyLock;",
        // The item may not exist either.
        "#[cfg(x)] use std::sync; type A = sync::LazyLock;",
    ] {
        assert_package(false, &[("lib.rs", source)], &[]);
    }
}

#[test]
fn keeps_names_that_removed_items_do_not_change() {
    for source in [
        "use std::sync as api; fn f() {\n#[cfg(x)] use std::sync as api; api::LazyLock::new(g); }",
        // Every item reached `std` no later than `core`.
        "#[cfg(x)] use core as std;\ntype A = std::sync::LazyLock;",
        "#[cfg(x)] use core::sync;\n fn f() { #[cfg(x)] use std; std::sync::LazyLock::new(g); }",
        // Both cannot exist in one build.
        "use std::{sync}; #[cfg(x)] use poly::sync;\ntype A = sync::LazyLock;",
        // The names only count in their own scope.
        "mod m { #[cfg(x)] use poly as std; }\ntype A = std::sync::LazyLock;",
        "use std::sync; fn f() { { #[cfg(x)] use poly::sync; }\nsync::LazyLock::new(g); }",
        "#[cfg(x)] mod m { mod std {} }\ntype A = std::sync::LazyLock;",
    ] {
        assert_package(false, &[("lib.rs", source)], &[(LAZY, 2)]);
    }
}

/// In edition 2015, `use` does not see the names of its own module.
#[test]
fn resolves_imports_from_the_crate_root_in_edition_2015() {
    let source = "mod compat {} mod child {\n use std::sync as compat;\n use compat::LazyLock;\n}";
    assert_package(true, &[("lib.rs", source)], &[]);
    assert_package(false, &[("lib.rs", source)], &[(LAZY, 3)]);
    // Other paths do.
    let source = "use std::sync::{self, LazyLock};\ntype A = sync::LazyLock;";
    assert_package(true, &[("lib.rs", source)], &[(LAZY, 1), (LAZY, 2)]);
}

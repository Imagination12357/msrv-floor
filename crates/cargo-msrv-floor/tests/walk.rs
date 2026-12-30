use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use cargo_msrv_floor::walk::{SourcePackage, Walk, walk};
use quote::ToTokens;
use tempfile::TempDir;

/// Writes `files` to a temporary directory and walks from `lib.rs`.
fn walk_files(files: &[(&str, &str)]) -> (TempDir, Walk) {
    walk_package(files, SourcePackage::default())
}

/// The same for a package with other properties.
fn walk_package(files: &[(&str, &str)], mut package: SourcePackage) -> (TempDir, Walk) {
    let dir = tempfile::tempdir().unwrap();
    for (path, source) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    package.targets.push(dir.path().join("lib.rs"));
    let walk = walk(&[package]);
    (dir, walk)
}

#[track_caller]
fn assert_files(dir: &TempDir, walk: &Walk, expected: &[&str]) {
    let actual: BTreeSet<PathBuf> = walk.files.iter().map(|f| f.path.clone()).collect();
    let expected: BTreeSet<PathBuf> = expected.iter().map(|p| dir.path().join(p)).collect();
    assert_eq!(actual, expected, "warnings: {:?}", walk.warnings);
    assert_eq!(walk.files.len(), expected.len(), "a file is listed twice");
}

const LIB: &str = "#![cfg_attr(docsrs, feature(x))] mod a; #[cfg(test)] mod t; fn f() {}";

#[test]
fn follows_mod_tree_only() {
    let (dir, walk) = walk_files(&[
        ("lib.rs", LIB),
        ("a.rs", ""),
        ("t.rs", ""),
        ("stray.rs", ""),
    ]);
    assert_files(&dir, &walk, &["lib.rs", "a.rs"]);
    assert_eq!(walk.skipped_cfg, 1);
    assert!(walk.warnings.is_empty());
}

#[test]
fn keeps_crate_with_inner_cfg_attr() {
    let (_dir, walk) = walk_files(&[("lib.rs", LIB), ("a.rs", "")]);
    let source = walk.files[0].ast.to_token_stream().to_string();
    assert!(source.contains("fn f"), "{source}");
}

#[test]
fn skips_file_with_inner_cfg() {
    let (dir, walk) = walk_files(&[
        ("lib.rs", "mod a;"),
        ("a.rs", "#![cfg(unix)] mod b;"),
        ("a/b.rs", ""),
    ]);
    assert_files(&dir, &walk, &["lib.rs"]);
    assert_eq!(walk.skipped_cfg, 1);
}

/// Other attributes in a `cfg_attr` leave the file in place.
#[test]
fn skips_file_with_inner_cfg_attr_that_adds_cfg() {
    for (attrs, skipped) in [
        ("#![cfg_attr(all(), cfg(any()))]", true),
        ("#![cfg_attr(a, allow(x), cfg_attr(b, cfg(c)))]", true),
        ("#![cfg_attr(docsrs, doc(cfg(x)))]", false),
        ("#![cfg_attr(cfg, doc = \"cfg(x)\", feature(x))]", false),
    ] {
        let source = format!("{attrs} mod b;");
        let (dir, walk) = walk_files(&[("lib.rs", "mod a;"), ("a.rs", &source), ("a/b.rs", "")]);
        let expected: &[&str] = match skipped {
            true => &["lib.rs"],
            false => &["lib.rs", "a.rs", "a/b.rs"],
        };
        assert_files(&dir, &walk, expected);
        assert_eq!(walk.skipped_cfg, usize::from(skipped), "{attrs}");
    }
}

#[test]
fn resolves_mod_rs_and_path_attr() {
    let (dir, walk) = walk_files(&[
        ("lib.rs", r#"mod b; #[path = "c_impl.rs"] mod c;"#),
        ("b/mod.rs", ""),
        ("c_impl.rs", ""),
    ]);
    assert_files(&dir, &walk, &["lib.rs", "b/mod.rs", "c_impl.rs"]);
}

#[test]
fn resolves_nested_modules_like_rustc() {
    let (dir, walk) = walk_files(&[
        (
            "lib.rs",
            r#"mod a; mod b; #[path = "p/q.rs"] mod q; mod r#try;"#,
        ),
        (
            "a.rs",
            r#"
            mod x;
            #[path = "sibling.rs"] mod y;
            mod inline { mod z; #[path = "w.rs"] mod w; }
            #[path = "dir"] mod renamed { mod v; }
            "#,
        ),
        ("a/x.rs", ""),
        ("sibling.rs", ""),
        ("a/inline/z.rs", ""),
        ("a/inline/w.rs", ""),
        ("dir/v.rs", ""),
        ("b/mod.rs", "mod c;"),
        ("b/c.rs", ""),
        // A file loaded through `#[path]` looks for modules next to itself.
        ("p/q.rs", "mod r;"),
        ("p/r.rs", ""),
        ("try.rs", ""),
    ]);
    assert_files(
        &dir,
        &walk,
        &[
            "lib.rs",
            "a.rs",
            "a/x.rs",
            "sibling.rs",
            "a/inline/z.rs",
            "a/inline/w.rs",
            "dir/v.rs",
            "b/mod.rs",
            "b/c.rs",
            "p/q.rs",
            "p/r.rs",
            "try.rs",
        ],
    );
    assert!(walk.warnings.is_empty(), "{:?}", walk.warnings);
}

#[test]
fn warns_on_parse_error_and_continues() {
    let (dir, walk) = walk_files(&[("lib.rs", "mod a;"), ("a.rs", "fn {")]);
    assert_files(&dir, &walk, &["lib.rs"]);
    assert_eq!(walk.warnings.len(), 1);
}

#[test]
fn warns_on_missing_module_and_continues() {
    let (dir, walk) = walk_files(&[("lib.rs", "mod missing; mod a;"), ("a.rs", "")]);
    assert_files(&dir, &walk, &["lib.rs", "a.rs"]);
    assert_eq!(walk.warnings.len(), 1);
}

#[test]
fn lists_repeated_file_once() {
    let (dir, walk) = walk_files(&[
        (
            "lib.rs",
            r#"mod a; #[path = "a.rs"] mod again; #[path = "sub/../a.rs"] mod dots;"#,
        ),
        ("a.rs", r#"#[path = "lib.rs"] mod cycle;"#),
        ("sub/other.rs", ""),
    ]);
    assert_files(&dir, &walk, &["lib.rs", "a.rs"]);
}

#[test]
fn removes_cfg_nodes_of_every_kind() {
    // Every node named `gated` carries a `cfg` or `cfg_attr`.
    let (_dir, walk) = walk_files(&[(
        "lib.rs",
        r#"
        #[cfg_attr(x, derive(Debug))] struct gated;
        struct S { #[cfg(x)] gated: u8, kept_field: u8 }
        struct T(#[cfg(x)] gated, u8);
        enum E { #[cfg(x)] gated, KeptVariant }
        impl S { #[cfg(x)] fn gated() {} fn kept_method() {} }
        trait R { #[cfg(x)] fn gated(); fn kept_trait_fn(); }
        extern "C" { #[cfg(x)] fn gated(); fn kept_foreign_fn(); }
        type F = fn(#[cfg(x)] gated, kept_fn_ptr: u8);
        fn f<#[cfg(x)] gated, U>(#[cfg(x)] gated: u8, kept_param: u8) {
            #[cfg(x)] let gated = 1;
            #[cfg(x)] gated();
            #[cfg(x)] { gated }
            #[cfg(x)] gated!();
            #[cfg(x)] target = gated;
            call(#[cfg(x)] gated, kept_arg);
            recv.method(#[cfg(x)] gated);
            [#[cfg(x)] gated, kept_elem];
            (#[cfg(x)] gated, 1);
            S { #[cfg(x)] gated: 1, kept_value: 1 };
            let S { #[cfg(x)] gated: _, kept_pat } = s;
            |#[cfg(x)] gated: u8, kept_input: u8| 1;
            match 1 { #[cfg(x)] 1 => gated, _ => kept_arm }
        }
        "#,
    )]);
    let source = walk.files[0].ast.to_token_stream().to_string();
    assert!(!source.contains("gated"), "{source}");
    for kept in [
        "kept_field",
        "KeptVariant",
        "kept_method",
        "kept_trait_fn",
        "kept_foreign_fn",
        "kept_param",
        "kept_arg",
        "kept_elem",
        "kept_value",
        "kept_arm",
        "kept_pat",
        "kept_input",
        "kept_fn_ptr",
    ] {
        assert!(source.contains(kept), "{kept} is missing: {source}");
    }
    assert_eq!(walk.skipped_cfg, 23);
}

#[test]
fn removes_rustversion_nodes() {
    let (_dir, walk) = walk_files(&[
        (
            "lib.rs",
            r#"
            #[rustversion::since(1.80)] use std::gated;
            #[rustversion::all(stable, not(before(1.80)))] mod gated {}
            #[::rustversion::attr(since(1.80), must_use)] fn gated() {}
            impl S { #[rustversion::before(1.80)] fn gated() {} fn kept_method() {} }
            trait T { #[rustversion::nightly] fn gated(); fn kept_trait_fn(); }
            extern "C" { #[rustversion::beta] fn gated(); }
            fn kept() { #[rustversion::any(nightly, beta)] fn gated() {} }
            #[since(1.80)] fn kept_other_macro() {}
            #[other::since(1.80)] fn kept_other_crate() {}
            #[my::rustversion::since(1.80)] fn kept_other_path() {}
            mod imports;
            mod crates;
            mod globs;
            "#,
        ),
        (
            "imports.rs",
            r#"
            #[since(1.80)] fn gated() {}
            #[until(1.80)] fn gated() {}
            #[before(1.80)] fn kept() {}
            use rustversion::{since, before as until};
            "#,
        ),
        (
            "crates.rs",
            r#"
            #[a::since(1.80)] fn gated() {}
            #[b::since(1.80)] fn gated() {}
            #[c(1.80)] fn gated() {}
            fn kept() { use b::not as c; }
            use a as b;
            extern crate rustversion as a;
            "#,
        ),
        (
            "globs.rs",
            "use *; use rustversion::*; #[stable] fn gated() {} #[inline] fn kept() {}",
        ),
    ]);
    for (file, kept) in walk.files.iter().zip([6, 1, 1, 1]) {
        let source = file.ast.to_token_stream().to_string();
        assert!(!source.contains("gated"), "{source}");
        assert_eq!(source.matches("fn kept").count(), kept, "{source}");
    }
    assert_eq!(walk.files.len(), 4);
    assert_eq!(walk.skipped_cfg, 13);
}

#[test]
fn removes_nodes_of_a_renamed_rustversion() {
    let package = SourcePackage {
        rustversion_crates: vec!["rv".to_string()],
        ..SourcePackage::default()
    };
    let source = "#[rv::since(1.80)] fn gated() {} #[rustversion::since(1.80)] fn gated() {}
        use rv::before; #[before(1.80)] fn gated() {} #[other::since(1.80)] fn kept() {}";
    let (_dir, walk) = walk_package(&[("lib.rs", source)], package);
    let source = walk.files[0].ast.to_token_stream().to_string();
    assert!(!source.contains("gated"), "{source}");
    assert!(source.contains("kept"), "{source}");
    assert_eq!(walk.skipped_cfg, 3);
}

#[test]
fn removes_test_and_bench_functions() {
    let (_dir, walk) = walk_files(&[(
        "lib.rs",
        r#"
        #[test] fn gated() {}
        #[bench] fn gated(b: &mut Bencher) {}
        #[tokio::test(flavor = "multi_thread")] async fn gated() {}
        #[test::kept] fn kept() {}
        "#,
    )]);
    let source = walk.files[0].ast.to_token_stream().to_string();
    assert!(!source.contains("gated"), "{source}");
    assert!(source.contains("kept"), "{source}");
    assert_eq!(walk.skipped_cfg, 0);
}

#[test]
fn records_renamed_std_crates_for_every_file() {
    let (_dir, walk) = walk_files(&[
        (
            "lib.rs",
            r#"
            #[cfg(feature = "std")] extern crate std as core;
            #[cfg(not(feature = "std"))] extern crate core as std;
            extern crate alloc;
            mod a;
            "#,
        ),
        ("a.rs", ""),
    ]);
    // Everything in `core` is also in `std`, and was there no later, so
    // `core as std` cannot make a `std` path need less.
    assert_eq!(walk.files.len(), 2);
    for file in &walk.files {
        assert_eq!(file.renamed_crates, ["core"]);
    }
}

#[test]
fn records_gated_items_with_std_crate_names_in_their_file() {
    for (source, expected) in [
        ("#[cfg(x)] use crate::poly as core;", vec!["core"]),
        ("mod m { #[cfg(x)] pub mod alloc {} }", vec!["alloc"]),
        (
            "fn f() { #[rustversion::before(1.81)] use poly::{core, std}; }",
            vec!["core", "std"],
        ),
        ("#[cfg(x)] use std::alloc;", vec!["alloc"]),
        ("#[cfg(x)] mod m { mod core {} }", vec![]),
        // The same crate, or one whose items reached `std` no later.
        (
            "#[cfg(x)] extern crate alloc; #[cfg(x)] use ::core; #[cfg(x)] use core as std;",
            vec![],
        ),
    ] {
        let (_dir, walk) = walk_files(&[("lib.rs", &format!("mod a; {source}")), ("a.rs", "")]);
        assert_eq!(walk.files[0].renamed_crates, expected, "{source}");
        assert!(walk.files[1].renamed_crates.is_empty(), "{source}");
    }
}

/// In edition 2015, `use` paths start at the crate root. Later, a module such as
/// `alloc` in the crate root changes nothing in other modules.
#[test]
fn applies_names_of_the_crate_root_only_in_edition_2015() {
    let files = [
        ("lib.rs", "mod core {} extern crate alloc; mod a;"),
        ("a.rs", "mod std {} mod b;"),
        ("a/b.rs", ""),
    ];
    for (edition_2015, expected) in [(true, vec!["core"]), (false, vec![])] {
        let package = SourcePackage {
            edition_2015,
            ..SourcePackage::default()
        };
        let (_dir, walk) = walk_package(&files, package);
        assert_eq!(walk.files.len(), 3);
        for file in &walk.files {
            assert_eq!(file.renamed_crates, expected, "{}", file.path.display());
        }
    }
}

#[test]
fn keeps_renamed_dependencies_apart_between_packages() {
    let dir = tempfile::tempdir().unwrap();
    let packages = [("a.rs", vec!["core".to_string()]), ("b.rs", vec![])].map(|(file, renamed)| {
        let path = dir.path().join(file);
        fs::write(&path, "").unwrap();
        SourcePackage {
            targets: vec![path],
            renamed_crates: renamed,
            ..SourcePackage::default()
        }
    });
    let walk = walk(&packages);
    assert_eq!(walk.files[0].renamed_crates, ["core"]);
    assert!(walk.files[1].renamed_crates.is_empty());
}

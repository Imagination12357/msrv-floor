# Sleuth Audit — msrv-floor — SA-001

- Status: Complete
- Baseline: `886541d`, clean. The review started at `c5bf08d`; the one commit in between changes only the schedule in `table.yml` and affects no finding.
- Scope: `crates`, `.github/workflows`, `Cargo.toml`, `README.md`, `AGENTS.md`, `docs/superpowers`. Excluded: `target`, `.audit`, license files.

## Summary

Nine active findings: six Important (five Confirmed, one Possible) and three Minor (two Confirmed, one Probable). None is Critical. One lead was disproven.

The design counts a floor above the real one as a failure. Eight of the nine findings can cause that; SA-001-008 concerns the release workflow. The most relevant are SA-001-001 and SA-001-002.

All 73 active tests and Clippy pass on Linux with Cargo 1.100.1. The findings come from cases the tests do not cover.

## Findings

### SA-001-001 — Items behind rustversion attributes raise the floor

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/walk.rs:346-350`
- Conditions: Source uses #[rustversion::since(1.80)] or a similar attribute macro that removes the item on older compilers.
- Failure and impact: The tool reports the version of code that older compilers never see, which is a floor above the real one.
- Evidence: is_gated accepts only cfg and cfg_attr, so the item stays in the AST. Reproduced: a since(1.80) import of LazyLock and a since(1.88) let chain gave 'floor: >= 1.88' and no skipped item. The rustversion source (src/expand.rs, try_cfg) returns an empty TokenStream when the condition is false.
- Relationships: related to SA-001-009

### SA-001-002 — Dependencies of default-members replace those of the root package

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/project.rs:266-273`
- Conditions: A workspace root that is also a package sets default-members, and the root manifest is analysed without --relax-deps.
- Failure and impact: Dependencies of other members count and those of the root package are lost, so the floor can be too high or too low.
- Evidence: load selects only the root package, but cargo tree runs without -p, so Cargo uses default-members. Reproduced: root depends on olddep (1.60), default member b on newdep (1.90). The default run reported newdep and 1.90, and never olddep. With --relax-deps, which removes default-members from the copy, it reported olddep and 1.60. Existing tests cover default-members only in a virtual workspace.

### SA-001-003 — A cfg-gated import named core, alloc or std is forgotten

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/walk.rs:70-72,97-111`
- Conditions: A gated use, such as #[cfg(not(has_core_error))] use crate::poly as core;, shadows a standard crate name and ungated code uses the name.
- Failure and impact: A path into the polyfill counts as a standard library API.
- Evidence: Gated renames are recorded only for extern crate items at the top of a file. The gated use is removed before Scope::new sees it, so resolve_name falls back to the real crate. Reproduced: impl core::error::Error for S gave 1.81. cargo check on 1.100.1 passes, and a constant that exists only in the polyfill trait proves which one is used.
- Relationships: related to SA-001-004, SA-001-005

### SA-001-004 — Edition 2015 use paths ignore modules of the crate root

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/rules.rs:107-135`
- Conditions: An edition 2015 crate has a root module named core or alloc, and another module imports from it with use core::... or use alloc::....
- Failure and impact: The local item counts as a standard library API.
- Evidence: In edition 2015 use paths start at the crate root. The scanner gets no edition and no root scope, so other files resolve the name to the standard crate. Reproduced with mod core and mod alloc in lib.rs and imports in a.rs: the tool reported 1.81 and 1.51. cargo check passes and uses the local trait constant.
- Relationships: related to SA-001-003

### SA-001-005 — A dependency renamed to core counts as the standard library

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/rules.rs:137-144`
- Conditions: Cargo.toml names a dependency core, alloc or std, for example core = { package = "poly", ... }.
- Failure and impact: Paths into that dependency raise the floor.
- Evidence: is_std_crate knows extern crate renames only; dependency names from the metadata are never passed to the scanner. Reproduced: a dependency with its own error::Error trait gave 'core::error 1.81'. cargo check passes and uses a constant that only the dependency has.
- Relationships: related to SA-001-003

### SA-001-009 — A macro on an enclosing module does not suppress trait rules

- Severity / Confidence: Important / Possible
- Location: `crates/cargo-msrv-floor/src/rules.rs:252-257`
- Conditions: An external attribute macro on a module rewrites an async fn, impl Trait or generic associated type in a trait inside it.
- Failure and impact: The tool reports 1.75 or 1.65 for syntax that the compiler never sees.
- Evidence: only_builtin looks at the trait and its items, not at enclosing modules. Reproduced: #[my::rewrite] mod m with a trait containing async fn gave 1.75. No widely used macro that does such a rewrite was identified. SA-002-011, merged here, found the same in the source at e750a54 (rules.rs:229-236, 274-282, 502-523) and no macro in the repository that does such a rewrite.
- Relationships: related to SA-001-001
- Follow-up: Look for a real module-level macro that rewrites these items.

### SA-001-006 — std prelude traits have version 1.38 in the table

- Severity / Confidence: Minor / Confirmed
- Location: `crates/msrv-floor-table/table.toml:162584-162585 (Clone; the others follow in the same block)`
- Conditions: Code names std::prelude::v1::Clone, Copy, Default, Eq, Ord, PartialEq or PartialOrd in full.
- Failure and impact: The floor becomes 1.38 although these paths exist since 1.0. Editions 2021 and 2024 hide the error.
- Evidence: The table has 1.38.0 for all seven, and the tool reported 1.38 for such imports. In Rust 1.31.0, src/libstd/prelude/v1.rs already re-exports them with since = 1.0.0. The current source has only the later re-export, so rustdoc JSON cannot show the older history.
- Relationships: related to SA-001-007

### SA-001-008 — A failed tag step makes the table release impossible to rerun

- Severity / Confidence: Minor / Confirmed
- Location: `.github/workflows/release.yml:76-89`
- Conditions: cargo publish succeeds, then the gh api call that creates the tag fails.
- Failure and impact: A rerun publishes the same version again and fails, so the tag has to be created by hand.
- Evidence: Static trace: the check step looks only for the Git tag, not at crates.io. Without the tag it sets the output again, cargo publish runs, and crates.io rejects an existing version. The tool job has the same order with gh release create. Not run.

### SA-001-007 — core::array::TryFromSliceError is one release too high

- Severity / Confidence: Minor / Probable
- Location: `crates/msrv-floor-table/table.toml:77432-77433`
- Conditions: Code uses core::array::TryFromSliceError and supports Rust 1.34.
- Failure and impact: The tool reports 1.35 instead of 1.34.
- Evidence: Scanner::api takes the newest version of all path prefixes, and the module has 1.35.0 while the type has 1.34.0. In the 1.34.0 source, core::array is public but unstable, the type is stable since 1.34.0, and visit_path in librustc/middle/stability.rs checks only the final definition. It was not compiled on 1.34. SA-002-010, merged here, found the same in the source at e750a54 (rules.rs:96-113, table.toml:77432-77441), again without compiling it on 1.34.
- Relationships: related to SA-001-006
- Follow-up: Compile use core::array::TryFromSliceError; with Rust 1.34.0.

## Disproven leads

- SA-001-010 — cfg on expressions with method calls, await or operators leaks through: Sixteen forms, including method chains, await, ?, casts, compound assignment and ranges, were all removed and counted as skipped.

## Coverage and limitations

All units below were reviewed.

- walk.rs: module tree and cfg removal
- rules.rs: syntax rules and std path resolution
- lib.rs, project.rs: metadata, editions, locked dependencies
- relax.rs: workspace copy and version search
- main.rs: report and CLI
- table-gen and msrv-floor-table: The 40787 API entries were checked by consistency queries (prefix newer than item, std newer than core/alloc) and spot checks, not one by one. The table was not regenerated.
- tests and fixtures: The ignored test samples_need_exactly_the_version_in_the_table was not run: older toolchains were not installed in the audit container and installing them needs permission. No comparison with cargo-msrv on real crates was run. Tests ran on Linux only, not on the user's Windows PC.
- .github/workflows: Static review only. No workflow was run; the existence of the pinned action versions was not checked.

Checks ran in a disposable container on a copy of the tracked sources. A completed audit does not prove that there are no other bugs.

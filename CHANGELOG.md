# Changelog

<!-- The section of a version becomes the text of its GitHub release. -->

## 0.1.0 (2026-12-31)

Find a lower bound on your Rust project's MSRV without compiling it.

`cargo msrv-floor` reports the newest Rust version that these need, and where they are:

- syntax, such as `let ... else`
- paths into `std`, `core` and `alloc`
- the edition
- the `rust-version` of dependencies

With `--relax-deps`, it looks for older dependency versions that work with an older Rust.

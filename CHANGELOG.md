# Changelog

<!-- The section of a version becomes the text of its GitHub release. -->

## 0.1.1 (2027-01-01)

Fixed:

- With `--relax-deps`, dev-dependencies could make the floor too high, because they can need newer versions of dependencies that they share with the package. For darling 0.20.11, the floor was 1.61 instead of 1.56.

## 0.1.0 (2026-12-31)

Find a lower bound on your Rust project's MSRV without compiling it.

`cargo msrv-floor` reports the newest Rust version that these need, and where they are:

- syntax, such as `let ... else`
- paths into `std`, `core` and `alloc`
- the edition
- the `rust-version` of dependencies

With `--relax-deps`, it looks for older dependency versions that work with an older Rust.

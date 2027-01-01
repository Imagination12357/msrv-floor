# Changelog

<!-- The section of a version becomes the text of its GitHub release. -->

## 0.2.0 (2027-01-01)

Breaking changes:

- Errors, such as a project that cannot be read, now exit with 2 instead of 1. 1 means that `--check` failed.
- In the library, `analyze` takes a `Dependencies` value instead of `relax_deps: bool`.

New options:

- `--check` fails if the declared `rust-version` is below the floor, for use in CI.
- `--no-deps` ignores dependencies.
- `--output-format minimal`, or `--format minimal`, prints only the floor, for use in scripts.

The library also has `project::members`, which lists the packages with their `rust-version`.

Fixed:

- A closed pipe, as in `cargo msrv-floor | head -1`, no longer causes a panic.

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

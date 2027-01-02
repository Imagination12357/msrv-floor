# Changelog

<!-- The section of a version becomes the text of its GitHub release. -->

## 0.3.0 (2027-01-02)

Breaking change:

- The package no longer contains a library, only the `cargo msrv-floor` command. Other programs can run the command with `--output-format minimal` or `--check`.

Faster, with the same results:

- `--check` loads a workspace only once and analyzes up to four members at the same time. With 20 members, it takes 1.5 seconds instead of 9.
- Cargo calls that do not need each other's results run at the same time. In this repository, `cargo msrv-floor` takes 0.24 seconds instead of 0.30. With `--relax-deps`, a small project takes 2.7 seconds instead of 3.5.

Less memory:

- The tool drops each source file after checking it. For rav1e 0.8.1, it needs at most 9 MB of heap memory instead of 70 MB.

The README explains how to install a smaller program.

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

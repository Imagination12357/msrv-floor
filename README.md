# cargo-msrv-floor

Find a lower bound on your Rust project's MSRV without compiling it.

## Install

```sh
cargo install cargo-msrv-floor
```

The table of Rust versions is built into the program. With Cargo 1.99 or older, install the tool again to get the newest table:

```sh
cargo install --force cargo-msrv-floor
```

Do not add `--locked`, because that installs the table from when this version of the tool was released. Cargo 1.100 and newer always install that table, so you only get a newer one with a new version of the tool.

For a program of about half the size, change the build settings. The installation then takes longer:

```sh
cargo install --force cargo-msrv-floor --config "profile.release.lto=true" --config "profile.release.codegen-units=1" --config "profile.release.panic='abort'"
```

## Usage

Run it in a Cargo project. In this repository, it prints:

```console
$ cargo msrv-floor --top 3
floor: >= 1.85   (table: Rust 1.101.0)

1.85  edition 2024                                                        crates/cargo-msrv-floor/Cargo.toml (+2)
1.85  dependency clap 4.6.10 and 14 more                                  Cargo.lock
1.83  dependency icu_collections 2.1.1 (from cargo_metadata) and 10 more  Cargo.lock

... 31 more (use --top to show more)
skipped: 5 cfg-gated items
```

`(+2)` means that two more places have the same requirement. `(from cargo_metadata)` means that the direct dependency `cargo_metadata` needs this one.

Options:

- `--manifest-path <PATH>`: the `Cargo.toml` of the project. By default, the tool looks in the current directory and its parents.
- `--relax-deps`: look for older dependency versions than those in `Cargo.lock`. See [below](#dependencies).
- `--no-deps`: ignore dependencies and check only the code and edition.
- `--top <N>`: the number of requirements to show. The default is 10.
- `--check`: fail if the declared `rust-version` is below the floor. See [below](#checking-rust-version-in-ci).
- `--output-format <FORMAT>`, or `--format`: `human` is the default. `minimal` prints only the floor, such as `1.80.0`, or `1.0.0` if there is no requirement.

Exit codes:

- `0`: success
- `1`: `--check` found a `rust-version` below the floor
- `2`: an error, such as a wrong option or a project that cannot be read

Warnings and errors go to stderr.

### Checking `rust-version` in CI

`--check` finds a `rust-version` that is too low, without compiling. For axum-core 0.4.5, it exits with 1 and prints:

```console
$ cargo msrv-floor --check --no-deps
axum-core: rust-version 1.57 is below the floor 1.65

1.65  let-else  src/extract/request_parts.rs:96
```

In a workspace without a root package, each member is compared with its own floor, and members without a `rust-version` are skipped. If no package declares one, that is an error.

Dependencies count too. In a library, newer versions in `Cargo.lock` can make the check fail although older ones would work. In that case, add `--relax-deps` or `--no-deps`.

A passing check does not prove that the `rust-version` is correct, because the floor can be too low.

### Finding the exact version

[cargo-msrv](https://github.com/foresterre/cargo-msrv) compiles the project to find the exact version. If the project compiles with the floor, the floor is the exact version. Otherwise, start the search there:

```sh
v=$(cargo msrv-floor --format minimal)
cargo msrv verify --rust-version "$v" -- cargo check --ignore-rust-version ||
  cargo msrv find --min "$v" -- cargo check --ignore-rust-version
```

Without `--ignore-rust-version`, Cargo refuses to use a Rust version below the declared `rust-version`.

Old versions of Cargo can fail for reasons unrelated to your code, and then the result is too high:

- Cargo older than 1.78 cannot read a `Cargo.lock` with `version = 4`. Add `--ignore-lockfile` before `--` in both commands. Cargo then chooses the dependency versions again.
- Cargo older than 1.56 does not know `--ignore-rust-version`. If the floor is lower and you declare no `rust-version`, leave out `-- cargo check --ignore-rust-version`.

## What the floor means

The project needs at least this Rust version, and possibly a newer one.

The floor is the highest version required by:

- syntax, such as `let ... else`
- paths into `std`, `core` and `alloc`, written in full or imported with `use`
- the edition
- the `rust-version` of dependencies

Dependencies count only if a build with default features on your platform uses them. Dev-dependencies do not count.

### Dependencies

Newer versions of dependencies often need a newer Rust. By default, the tool uses the versions in `Cargo.lock`, so the floor is for a build with that lockfile. Without a lockfile, dependencies are not checked. If the dependencies need a newer Rust than your code does, the report says so:

```text
floor: >= 1.85   (table: Rust 1.101.0)
set by dependencies in Cargo.lock; your code needs >= 1.56
try --relax-deps to look for older dependency versions

1.85  dependency clap 4.6.10 and 7 more                Cargo.lock
1.71  dependency serde 1.0.230 (from toml) and 3 more  Cargo.lock

... 9 more (use --top to show more)
```

With `--relax-deps`, the tool looks for older versions that `Cargo.toml` allows. The same project then gives:

```text
floor: >= 1.65   (table: Rust 1.101.0)
set by dependencies; your code needs >= 1.56
this is an estimate: other dependency versions may need less

1.65  dependency anstyle 1.0.8 (from clap) and 10 more  Cargo.toml
1.64  dependency anstream 0.3.2 (from clap) and 4 more  Cargo.toml

... 8 more (use --top to show more)
```

This does not change your project, but it takes longer and may use the network. The result is an estimate, because Cargo chooses the versions and may miss a combination that supports an even older Rust. If the search fails, the tool uses `Cargo.lock` and prints a warning.

### Limits

These are not checked:

- method calls and associated functions, such as `Duration::from_mins`
- CPU-specific functions, such as `core::arch::x86_64::_mm_add_ps`
- code inside macro calls
- code behind `cfg` or attributes of the `rustversion` crate, which is counted as skipped
- tests, examples and benchmarks

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

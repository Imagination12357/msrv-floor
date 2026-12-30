# cargo-msrv-floor

Find a lower bound on your Rust project's MSRV without compiling it.

## Install

It is not on crates.io yet. Install it from this repository:

```sh
cargo install --git https://github.com/Imagination12357/msrv-floor cargo-msrv-floor
```

The table of Rust versions is built into the program. To get a newer table, run the same command with `--force`.

## Usage

Run it in a Cargo project. This is the output for this repository:

```console
$ cargo msrv-floor --top 3
floor: >= 1.85   (table: Rust 1.101.0)

1.85  edition 2024                                  crates/cargo-msrv-floor/Cargo.toml (+2)
1.85  dependency clap 4.6.10 and 13 more            Cargo.lock
1.83  dependency icu_collections 2.1.1 and 10 more  Cargo.lock

... 33 more (use --top to show more)
skipped: 2 cfg-gated items
```

`(+2)` means two more places with the same requirement. Options:

- `--manifest-path <PATH>`: the `Cargo.toml` of the project. By default it is searched for from the current directory.
- `--top <N>`: the number of requirements to show. The default is 10.

## What the floor means

The project needs at least this Rust version. It may need a newer one. For the exact version, use [cargo-msrv](https://github.com/foresterre/cargo-msrv), which compiles the project.

The floor is the highest version required by:

- syntax, such as `let ... else`
- paths into `std`, `core` and `alloc`, written in full or imported with `use`
- the edition
- the `rust-version` of dependencies

Dependency versions come from the current `Cargo.lock`. Another lockfile may give a lower floor. Without a lockfile, dependencies are not checked. Only normal and build dependencies with default features on the current platform count.

These are not checked:

- method calls and associated functions, such as `Duration::from_mins`
- code inside macro calls
- code behind `cfg`, which is counted as skipped
- tests, examples and benchmarks

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

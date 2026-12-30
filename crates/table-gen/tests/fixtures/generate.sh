#!/bin/sh
# Regenerates the JSON files from the fake crates. Run it with a toolchain
# whose rustdoc writes format 61, such as 1.99.1:
#
#   RUSTUP_TOOLCHAIN=1.99.1 sh crates/table-gen/tests/fixtures/generate.sh
set -eu
cd "$(dirname "$0")"
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
export RUSTC_BOOTSTRAP=1

externs=
for crate in fake_core fake_alloc fake_std; do
    flags="--edition 2024 --crate-type lib --cap-lints allow -L $out $externs"
    rustc $flags --emit metadata --out-dir "$out" $crate.rs
    rustdoc $flags -Z unstable-options --output-format json --out-dir "$out" $crate.rs
    # Drop the directories of this machine from the paths of compiled crates.
    sed 's|"path":"[^"]*[\\/]\([^"\\/]*\)"|"path":"\1"|g' "$out/$crate.json" > $crate.json
    externs="$externs --extern $crate"
done

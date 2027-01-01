use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use cargo_msrv_floor::{Table, analyze};
use clap::Parser;

mod report;

// Cargo runs `cargo msrv-floor` as `cargo-msrv-floor msrv-floor`.
#[derive(Parser)]
#[command(name = "cargo", bin_name = "cargo")]
enum Cargo {
    // `about` without a value is the package description.
    #[command(version, about)]
    MsrvFloor(Args),
}

#[derive(clap::Args)]
struct Args {
    /// Path to the Cargo.toml of the project [default: search from the current directory]
    #[arg(long, value_name = "PATH")]
    manifest_path: Option<PathBuf>,

    /// Look for older dependency versions than those in Cargo.lock
    #[arg(long)]
    relax_deps: bool,

    /// Number of requirements to show
    #[arg(long, value_name = "N", default_value_t = 10)]
    top: usize,
}

fn main() -> ExitCode {
    let Cargo::MsrvFloor(args) = Cargo::parse();
    run(&args).unwrap_or_else(|error| {
        eprintln!("error: {error:#}");
        // 1 is for a failed check. Clap also uses 2 for wrong arguments.
        ExitCode::from(2)
    })
}

fn run(args: &Args) -> anyhow::Result<ExitCode> {
    let table = Table::parse(msrv_floor_table::TABLE)?;
    let analysis = analyze(args.manifest_path.as_deref(), args.relax_deps, &table)?;
    for warning in &analysis.warnings {
        eprintln!("warning: {warning}");
    }
    print(&report::render(
        &analysis,
        &table.rust,
        args.top,
        args.relax_deps,
    ))?;
    Ok(ExitCode::SUCCESS)
}

/// Writes to stdout. Unlike `print!`, does not panic if the pipe is closed.
fn print(text: &str) -> anyhow::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
        .context("could not write the output")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_defaults_top_to_ten() {
        let Cargo::MsrvFloor(args) = Cargo::parse_from(["cargo", "msrv-floor"]);
        assert_eq!(args.top, 10);
        assert!(!args.relax_deps);
        assert_eq!(args.manifest_path, None);
    }
}

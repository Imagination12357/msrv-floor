use std::path::PathBuf;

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

fn main() -> anyhow::Result<()> {
    let Cargo::MsrvFloor(args) = Cargo::parse();
    let table = Table::parse(msrv_floor_table::TABLE)?;
    let analysis = analyze(args.manifest_path.as_deref(), args.relax_deps, &table)?;
    for warning in &analysis.warnings {
        eprintln!("warning: {warning}");
    }
    print!(
        "{}",
        report::render(&analysis, &table.rust, args.top, args.relax_deps)
    );
    Ok(())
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

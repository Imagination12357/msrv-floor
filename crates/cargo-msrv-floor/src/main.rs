use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::Parser;

use crate::analysis::{Dependencies, Table, analyze, analyze_members};
use crate::project::Project;

mod analysis;
mod project;
mod relax;
mod report;
mod rules;
#[cfg(test)]
mod tests;
mod walk;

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

    /// Ignore dependencies and check only the code and edition
    #[arg(long, conflicts_with = "relax_deps")]
    no_deps: bool,

    /// Number of requirements to show
    #[arg(long, value_name = "N", default_value_t = 10)]
    top: usize,

    /// Output format
    #[arg(
        long,
        visible_alias = "format",
        value_name = "FORMAT",
        value_enum,
        default_value_t = OutputFormat::Human
    )]
    output_format: OutputFormat,

    /// Fail if the declared rust-version is below the floor
    #[arg(long, conflicts_with = "output_format")]
    check: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum OutputFormat {
    /// The floor and the requirements behind it
    Human,
    /// Only the floor, such as 1.80.0
    Minimal,
}

impl Args {
    fn dependencies(&self) -> Dependencies {
        match (self.no_deps, self.relax_deps) {
            (true, _) => Dependencies::Ignored,
            (false, true) => Dependencies::Relaxed,
            (false, false) => Dependencies::Locked,
        }
    }
}

fn main() -> ExitCode {
    let Cargo::MsrvFloor(args) = Cargo::parse();
    run(&args).unwrap_or_else(|error| {
        log(&format!("error: {error:#}"));
        // 1 is for a failed check. Clap also uses 2 for wrong arguments.
        ExitCode::from(2)
    })
}

fn run(args: &Args) -> anyhow::Result<ExitCode> {
    let table = Table::parse(msrv_floor_table::TABLE)?;
    let project = Project::load(args.manifest_path.as_deref(), !args.no_deps)?;
    if args.check {
        return check(args, &project, &table);
    }
    let analysis = analyze(&project, project.package(), args.dependencies(), &table);
    for warning in &analysis.warnings {
        log(&format!("warning: {warning}"));
    }
    let text = match args.output_format {
        OutputFormat::Human => report::render(&analysis, &table.rust, args.top, args.relax_deps),
        OutputFormat::Minimal => {
            if report::is_estimate(&analysis) {
                log(&format!("warning: {}", report::ESTIMATE));
            }
            report::minimal(&analysis)
        }
    };
    print(&text)?;
    Ok(ExitCode::SUCCESS)
}

/// Compares the declared version of every package with its own floor.
fn check(args: &Args, project: &Project, table: &Table) -> anyhow::Result<ExitCode> {
    let members = project.members();
    let manifests: Vec<&Path> = members
        .iter()
        .filter(|member| member.rust_version.is_some())
        .map(|member| member.manifest.as_path())
        .collect();
    if manifests.is_empty() {
        bail!("no package declares a rust-version");
    }
    let analyses = analyze_members(project, &manifests, args.dependencies(), table)?;
    let mut analyses = analyses.iter();
    let mut warnings = BTreeSet::new();
    let mut results = Vec::new();
    let mut passed = true;
    for member in &members {
        let name = &member.name;
        let declared = member.rust_version.as_ref();
        // Only members that declare a version were analyzed.
        let Some((declared, analysis)) = declared.and_then(|v| Some((v, analyses.next()?))) else {
            results.push(format!("{name}: skipped (no rust-version)\n"));
            continue;
        };
        for warning in &analysis.warnings {
            // Members often have the same problem, such as a missing lockfile.
            if warnings.insert(warning.clone()) {
                log(&format!("warning: {warning}"));
            }
        }
        let check = report::check(name, declared, analysis, args.top, args.relax_deps);
        passed &= check.passed;
        results.push(check.text);
    }
    print(&report::join(&results))?;
    Ok(match passed {
        true => ExitCode::SUCCESS,
        false => ExitCode::from(1),
    })
}

/// Writes to stdout. Unlike `print!`, does not panic if the pipe is closed.
fn print(text: &str) -> anyhow::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
        .context("could not write the output")
}

/// Writes a line to stderr. Unlike `eprintln!`, does not panic if it is closed,
/// because then there is no place left to report that.
fn log(line: &str) {
    let _ = writeln!(io::stderr(), "{line}");
}

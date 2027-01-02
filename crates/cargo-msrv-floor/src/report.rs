//! Formats the results as text.

use std::collections::HashMap;
use std::path::Path;

use semver::Version;

use crate::analysis::{Analysis, Finding};

pub const ESTIMATE: &str = "this is an estimate: other dependency versions may need less";

/// Formats the floor and the `top` highest requirements. `relax_deps` tells
/// whether older dependency versions have been tried.
pub fn render(analysis: &Analysis, table_rust: &Version, top: usize, relax_deps: bool) -> String {
    let rows = rows(analysis);
    let mut sections = vec![match rows.first() {
        Some(row) => format!(
            "floor: >= {}   (table: Rust {table_rust})",
            short(row.version)
        ),
        None => "floor: no requirement found".to_string(),
    }];
    if let Some(note) = dependency_note(&rows, relax_deps) {
        sections[0] += &note;
    }

    let shown = &rows[..top.min(rows.len())];
    if !shown.is_empty() {
        sections.push(table(shown));
    }

    let mut notes = Vec::new();
    notes.extend(hidden_note(rows.len() - shown.len()));
    match analysis.skipped_cfg {
        0 => {}
        1 => notes.push("skipped: 1 cfg-gated item".to_string()),
        count => notes.push(format!("skipped: {count} cfg-gated items")),
    }
    if !notes.is_empty() {
        sections.push(notes.join("\n"));
    }
    sections.join("\n\n") + "\n"
}

/// The result of comparing a declared `rust-version` with the floor.
pub struct Check {
    pub text: String,
    pub passed: bool,
}

/// Compares the `declared` version of the package `name` with the floor. If it is
/// too low, shows the `top` highest requirements above it.
pub fn check(
    name: &str,
    declared: &Version,
    analysis: &Analysis,
    top: usize,
    relax_deps: bool,
) -> Check {
    let rows = rows(analysis);
    let declared_text = short(declared);
    let Some(highest) = rows.first() else {
        return Check {
            text: format!("{name}: ok (rust-version {declared_text}, no requirement found)\n"),
            passed: true,
        };
    };
    let floor = short(highest.version);
    if highest.version <= declared {
        return Check {
            text: format!("{name}: ok (rust-version {declared_text}, floor {floor})\n"),
            passed: true,
        };
    }

    let note = dependency_note(&rows, relax_deps).unwrap_or_default();
    let mut sections = vec![format!(
        "{name}: rust-version {declared_text} is below the floor {floor}{note}"
    )];
    // The highest version comes first.
    let newer = rows.partition_point(|row| row.version > declared);
    let shown = top.min(newer);
    if shown > 0 {
        sections.push(table(&rows[..shown]));
    }
    sections.extend(hidden_note(newer - shown));
    Check {
        text: sections.join("\n\n") + "\n",
        passed: false,
    }
}

/// Joins the results of several packages, with empty lines around long ones.
pub fn join(results: &[String]) -> String {
    let is_long = |result: &str| result.lines().count() > 1;
    let mut text = String::new();
    for (index, result) in results.iter().enumerate() {
        if index > 0 && (is_long(result) || is_long(&results[index - 1])) {
            text.push('\n');
        }
        text += result;
    }
    text
}

/// Formats only the floor. Without a requirement, every version may work.
pub fn minimal(analysis: &Analysis) -> String {
    let floor = analysis.findings.iter().map(|finding| &finding.version);
    match floor.max() {
        Some(version) => format!("{version}\n"),
        None => "1.0.0\n".to_string(),
    }
}

/// Returns whether only relaxed dependencies need the floor. Other versions of
/// them may need less.
pub fn is_estimate(analysis: &Analysis) -> bool {
    rows(analysis)
        .first()
        .is_some_and(|row| is_dependency(row) && !is_locked(row))
}

/// Aligns the rows in columns.
fn table(shown: &[Row]) -> String {
    let width = |text: fn(&Row) -> usize| shown.iter().map(text).max().unwrap_or(0);
    let version_width = width(|row| short(row.version).len());
    let label_width = width(|row| row.label.len());
    let lines: Vec<String> = shown
        .iter()
        .map(|row| {
            let extra = match row.count {
                1 => String::new(),
                count => format!(" (+{})", count - 1),
            };
            format!(
                "{:version_width$}  {:label_width$}  {}{extra}",
                short(row.version),
                row.label,
                location(&row.first),
            )
        })
        .collect();
    lines.join("\n")
}

fn hidden_note(hidden: usize) -> Option<String> {
    (hidden > 0).then(|| format!("... {hidden} more (use --top to show more)"))
}

/// Explains a floor that only the dependencies need. It is less certain than
/// other evidence, because the project may work with other versions of them.
fn dependency_note(rows: &[Row], relax_deps: bool) -> Option<String> {
    // At the same version, dependencies come after the other evidence.
    let highest = rows.first().filter(|row| is_dependency(row))?;
    let locked = is_locked(highest);

    let mut note = "\nset by dependencies".to_string();
    if locked {
        note += " in Cargo.lock";
    }
    if let Some(code) = rows.iter().find(|row| !is_dependency(row)) {
        note += &format!("; your code needs >= {}", short(code.version));
    }
    if !locked {
        note += &format!("\n{ESTIMATE}");
    } else if !relax_deps {
        note += "\ntry --relax-deps to look for older dependency versions";
    }
    Some(note)
}

/// All findings with the same label, or all dependencies with the same version.
#[derive(Clone)]
struct Row<'a> {
    version: &'a Version,
    label: String,
    /// The first file and line.
    first: (String, Option<u32>),
    count: usize,
}

/// Groups the findings, highest version first. Within a version, dependencies
/// come last and share one row, so that they do not hide the other evidence.
fn rows(analysis: &Analysis) -> Vec<Row<'_>> {
    let mut groups: HashMap<&str, Row> = HashMap::new();
    for Finding {
        version,
        label,
        location,
    } in &analysis.findings
    {
        let first = (display_path(&location.file, &analysis.root), location.line);
        groups
            .entry(label)
            .and_modify(|row| {
                row.version = row.version.max(version);
                row.count += 1;
                if first < row.first {
                    row.first.clone_from(&first);
                }
            })
            .or_insert(Row {
                version,
                label: label.clone(),
                first,
                count: 1,
            });
    }
    let mut rows: Vec<Row> = groups.into_values().collect();
    rows.sort_by(|a, b| {
        let key = |row: &Row| (is_dependency(row), row.label.clone());
        b.version.cmp(a.version).then_with(|| key(a).cmp(&key(b)))
    });

    let mut grouped = Vec::new();
    for rows in rows.chunk_by(|a, b| a.version == b.version && is_dependency(a) && is_dependency(b))
    {
        let mut row = rows[0].clone();
        if rows.len() > 1 {
            row.label += &format!(" and {} more", rows.len() - 1);
        }
        grouped.push(row);
    }
    grouped
}

fn is_dependency(row: &Row) -> bool {
    row.label.starts_with("dependency ")
}

/// Returns whether the version of a dependency comes from the lock file.
fn is_locked(row: &Row) -> bool {
    row.first.0.ends_with("Cargo.lock")
}

/// Returns the path relative to `root` with `/` separators, or the full path if
/// the file is somewhere else.
fn display_path(file: &Path, root: &Path) -> String {
    match file.strip_prefix(root) {
        Ok(relative) => relative
            .iter()
            .map(|part| part.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        Err(_) => file.display().to_string(),
    }
}

fn location((file, line): &(String, Option<u32>)) -> String {
    match line {
        Some(line) => format!("{file}:{line}"),
        None => file.clone(),
    }
}

/// Formats 1.80.0 as `1.80`.
fn short(version: &Version) -> String {
    match version.patch {
        0 => format!("{}.{}", version.major, version.minor),
        _ => version.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::analysis::Location;

    fn analysis(skipped_cfg: usize, findings: &[(&str, &str, &str, Option<u32>)]) -> Analysis {
        let root = PathBuf::from("project");
        Analysis {
            findings: findings
                .iter()
                .map(|(version, label, file, line)| Finding {
                    version: Version::parse(version).unwrap(),
                    label: label.to_string(),
                    location: Location {
                        file: root.join(file),
                        line: *line,
                    },
                })
                .collect(),
            root,
            skipped_cfg,
            warnings: Vec::new(),
        }
    }

    fn mixed() -> Analysis {
        analysis(
            4,
            &[
                ("1.65.0", "let-else", "src/b.rs", Some(9)),
                ("1.80.0", "std::sync::LazyLock", "src/a.rs", Some(3)),
                ("1.65.0", "let-else", "src/b.rs", Some(1)),
                ("1.65.0", "let-else", "src/c.rs", Some(1)),
            ],
        )
    }

    fn table_rust() -> Version {
        Version::new(1, 99, 0)
    }

    #[test]
    fn renders_grouped_sorted_output() {
        assert_eq!(
            render(&mixed(), &table_rust(), 1, false),
            "floor: >= 1.80   (table: Rust 1.99.0)\n\n\
             1.80  std::sync::LazyLock  src/a.rs:3\n\n\
             ... 1 more (use --top to show more)\n\
             skipped: 4 cfg-gated items\n"
        );
    }

    #[test]
    fn renders_extra_location_count() {
        assert_eq!(
            render(&mixed(), &table_rust(), 2, false),
            "floor: >= 1.80   (table: Rust 1.99.0)\n\n\
             1.80  std::sync::LazyLock  src/a.rs:3\n\
             1.65  let-else             src/b.rs:1 (+2)\n\n\
             skipped: 4 cfg-gated items\n"
        );
    }

    #[test]
    fn renders_versions_labels_and_files_without_line() {
        let analysis = analysis(
            1,
            &[
                ("1.56.0", "edition 2021", "Cargo.toml", None),
                ("1.100.0", "b", "src/a.rs", Some(1)),
                ("1.71.1", "dependency x 1.0.0", "Cargo.lock", None),
                ("1.100.0", "a", "src/a.rs", Some(10)),
            ],
        );
        assert_eq!(
            render(&analysis, &table_rust(), 10, false),
            "floor: >= 1.100   (table: Rust 1.99.0)\n\n\
             1.100   a                   src/a.rs:10\n\
             1.100   b                   src/a.rs:1\n\
             1.71.1  dependency x 1.0.0  Cargo.lock\n\
             1.56    edition 2021        Cargo.toml\n\n\
             skipped: 1 cfg-gated item\n"
        );
    }

    #[test]
    fn groups_dependencies_after_other_evidence() {
        let lock = "Cargo.lock";
        let analysis = analysis(
            0,
            &[
                ("1.85.0", "dependency clap 4.6.10", lock, None),
                ("1.85.0", "dependency toml 1.2.3", lock, None),
                ("1.85.0", "dependency clap_lex 1.1.2", lock, None),
                ("1.85.0", "edition 2024", "Cargo.toml", None),
                ("1.70.0", "dependency a 0.1.0", lock, None),
                ("1.65.0", "let-else", "src/a.rs", Some(1)),
                ("1.60.0", "dependency b 0.1.0", lock, None),
                ("1.60.0", "dependency c 0.1.0", lock, None),
            ],
        );
        assert_eq!(
            render(&analysis, &table_rust(), 3, false),
            "floor: >= 1.85   (table: Rust 1.99.0)\n\n\
             1.85  edition 2024                       Cargo.toml\n\
             1.85  dependency clap 4.6.10 and 2 more  Cargo.lock\n\
             1.70  dependency a 0.1.0                 Cargo.lock\n\n\
             ... 2 more (use --top to show more)\n"
        );
    }

    #[test]
    fn renders_only_the_floor_for_top_zero() {
        assert_eq!(
            render(&mixed(), &table_rust(), 0, false),
            "floor: >= 1.80   (table: Rust 1.99.0)\n\n\
             ... 2 more (use --top to show more)\n\
             skipped: 4 cfg-gated items\n"
        );
    }

    #[test]
    fn explains_floor_set_by_dependencies() {
        let note = |file: &str, code: &[(&str, &str, &str, Option<u32>)], relax: bool| {
            let mut findings = vec![("1.70.0", "dependency a 1.0.0", file, None)];
            findings.extend_from_slice(code);
            let output = render(&analysis(0, &findings), &table_rust(), 0, relax);
            let (first, _) = output.split_once("\n\n").unwrap();
            let (_, note) = first.split_once('\n').unwrap_or_default();
            note.to_string()
        };
        let older = [("1.65.0", "let-else", "src/a.rs", Some(1))];
        let same = [("1.70.0", "x", "src/a.rs", Some(1))];
        let hint = "\ntry --relax-deps to look for older dependency versions";
        let locked = "set by dependencies in Cargo.lock; your code needs >= 1.65";
        assert_eq!(note("Cargo.lock", &older, false), format!("{locked}{hint}"));
        // Relaxing was not possible.
        assert_eq!(note("Cargo.lock", &older, true), locked);
        assert_eq!(
            note("Cargo.lock", &[], false),
            format!("set by dependencies in Cargo.lock{hint}")
        );
        assert_eq!(
            note("Cargo.toml", &older, true),
            "set by dependencies; your code needs >= 1.65\n\
             this is an estimate: other dependency versions may need less"
        );
        assert_eq!(note("Cargo.lock", &same, false), "");
    }

    #[test]
    fn renders_no_requirement() {
        assert_eq!(
            render(&analysis(0, &[]), &table_rust(), 10, false),
            "floor: no requirement found\n"
        );
        assert_eq!(
            render(&analysis(2, &[]), &table_rust(), 10, false),
            "floor: no requirement found\n\nskipped: 2 cfg-gated items\n"
        );
    }

    #[test]
    fn keeps_full_path_outside_root() {
        let mut analysis = analysis(0, &[("1.65.0", "let-else", "src/a.rs", Some(1))]);
        let file = PathBuf::from("other").join("src").join("a.rs");
        analysis.findings[0].location.file.clone_from(&file);
        let output = render(&analysis, &table_rust(), 10, false);
        assert!(
            output.ends_with(&format!("  {}:1\n", file.display())),
            "{output}"
        );
    }

    #[test]
    fn minimal_prints_three_components() {
        assert_eq!(minimal(&mixed()), "1.80.0\n");
        let patch = analysis(0, &[("1.71.1", "x", "src/a.rs", Some(1))]);
        assert_eq!(minimal(&patch), "1.71.1\n");
    }

    #[test]
    fn minimal_prints_1_0_0_without_requirement() {
        assert_eq!(minimal(&analysis(0, &[])), "1.0.0\n");
    }

    #[test]
    fn only_relaxed_dependencies_are_an_estimate() {
        let dependency = |file| ("1.70.0", "dependency a 1.0.0", file, None);
        let code = ("1.70.0", "x", "src/a.rs", Some(1));
        assert!(is_estimate(&analysis(0, &[dependency("Cargo.toml")])));
        assert!(!is_estimate(&analysis(0, &[dependency("Cargo.lock")])));
        assert!(!is_estimate(&analysis(
            0,
            &[dependency("Cargo.toml"), code]
        )));
        assert!(!is_estimate(&analysis(0, &[])));
    }

    fn check_mixed(declared: &str) -> Check {
        let findings = [
            ("1.80.0", "std::sync::LazyLock", "src/a.rs", Some(3)),
            ("1.65.0", "let-else", "src/b.rs", Some(1)),
            ("1.56.0", "edition 2021", "Cargo.toml", None),
        ];
        let declared = Version::parse(declared).unwrap();
        check("a", &declared, &analysis(2, &findings), 10, false)
    }

    #[test]
    fn check_passes_at_the_same_version() {
        let check = check_mixed("1.80.0");
        assert!(check.passed);
        assert_eq!(check.text, "a: ok (rust-version 1.80, floor 1.80)\n");
    }

    #[test]
    fn check_passes_without_requirement() {
        let check = check("a", &Version::new(1, 65, 0), &analysis(1, &[]), 10, false);
        assert!(check.passed);
        assert_eq!(
            check.text,
            "a: ok (rust-version 1.65, no requirement found)\n"
        );
    }

    #[test]
    fn check_shows_only_newer_requirements() {
        let newest = check_mixed("1.65.0");
        assert!(!newest.passed);
        assert_eq!(
            newest.text,
            "a: rust-version 1.65 is below the floor 1.80\n\n\
             1.80  std::sync::LazyLock  src/a.rs:3\n"
        );
        let declared = Version::new(1, 50, 0);
        let limited = check("a", &declared, &mixed(), 1, false);
        assert_eq!(
            limited.text,
            "a: rust-version 1.50 is below the floor 1.80\n\n\
             1.80  std::sync::LazyLock  src/a.rs:3\n\n\
             ... 1 more (use --top to show more)\n"
        );
    }

    #[test]
    fn check_explains_floor_set_by_dependencies() {
        let findings = [
            ("1.70.0", "dependency a 1.0.0", "Cargo.lock", None),
            ("1.56.0", "edition 2021", "Cargo.toml", None),
        ];
        let declared = Version::new(1, 60, 0);
        let check = check("a", &declared, &analysis(0, &findings), 10, false);
        assert_eq!(
            check.text,
            "a: rust-version 1.60 is below the floor 1.70\n\
             set by dependencies in Cargo.lock; your code needs >= 1.56\n\
             try --relax-deps to look for older dependency versions\n\n\
             1.70  dependency a 1.0.0  Cargo.lock\n"
        );
    }

    #[test]
    fn join_separates_only_long_results() {
        let texts = ["a\n", "b\n", "c\n\nd\n", "e\n"].map(String::from);
        assert_eq!(join(&texts), "a\nb\n\nc\n\nd\n\ne\n");
    }
}

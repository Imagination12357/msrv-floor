//! Generates `table.toml` from the rustdoc JSON of the standard library and the
//! list of accepted language features.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail, ensure};
use clap::Parser;
use rustdoc_types::{Crate, FORMAT_VERSION, Id, Item, ItemEnum, ItemKind};
use rustdoc_types::{StabilityLevel, Visibility};
use semver::Version;
use serde::Deserialize;

/// Prints the new language features.
#[derive(Parser)]
struct Args {
    /// rustdoc JSON files of core, alloc and std
    #[arg(long, required = true, num_args = 1..)]
    json: Vec<PathBuf>,

    /// compiler/rustc_feature/src/accepted.rs
    #[arg(long)]
    accepted: PathBuf,

    /// Rust release that the inputs belong to
    #[arg(long)]
    rust: Version,

    /// Table to write. An existing one is used to find new features.
    #[arg(long)]
    out: PathBuf,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let previous = if args.out.exists() {
        feature_names(&read(&args.out)?)
    } else {
        HashSet::new()
    };

    let features = accepted_features(&read(&args.accepted)?);
    ensure!(
        !features.is_empty(),
        "no features found in {}",
        args.accepted.display()
    );
    let mut apis = Library::load(&args.json)?.apis();
    prune(&mut apis);
    fs::write(&args.out, render(&args.rust, &features, &apis))?;

    for name in features.keys() {
        if !previous.contains(name) {
            println!("{name}");
        }
    }
    Ok(())
}

fn read(path: &Path) -> anyhow::Result<String> {
    fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))
}

/// Lists the language features in a table that [`render`] wrote. Only they have a
/// `name`; an API has a `path`.
fn feature_names(table: &str) -> HashSet<String> {
    table
        .lines()
        .filter_map(|line| line.strip_prefix("name = \"")?.strip_suffix('"'))
        .map(String::from)
        .collect()
}

/// Reads lines such as `(accepted, let_else, "1.65.0", Some(87335)),`. Features
/// without a release number are left out.
fn accepted_features(source: &str) -> BTreeMap<String, Version> {
    source
        .lines()
        .filter_map(|line| {
            let mut fields = line.trim().strip_prefix("(accepted, ")?.split(", ");
            let name = fields.next()?;
            let version = fields.next()?.trim_matches('"');
            Some((name.to_string(), Version::parse(version).ok()?))
        })
        .collect()
}

fn render(
    rust: &Version,
    features: &BTreeMap<String, Version>,
    apis: &BTreeMap<String, Version>,
) -> String {
    let mut table = format!("rust = \"{rust}\"\n");
    for (kind, key, entries) in [("feature", "name", features), ("api", "path", apis)] {
        for (name, version) in entries {
            // Writing to a string cannot fail.
            let _ = write!(
                table,
                "\n[[{kind}]]\n{key} = \"{name}\"\nversion = \"{version}\"\n"
            );
        }
    }
    table
}

/// Removes the entries that no report needs. A report names the first item with
/// the highest version on a path, so an item that is not newer than its parents
/// never appears.
///
/// CPU-specific items such as `core::arch::x86_64::_mm_add_ps` are removed as
/// well. They are most of the library, but code that uses them is nearly always
/// behind `cfg` and skipped.
fn prune(apis: &mut BTreeMap<String, Version>) {
    let all = apis.clone();
    apis.retain(|path, version| {
        let names: Vec<&str> = path.split("::").collect();
        let mut parents = (2..names.len()).filter_map(|end| all.get(&names[..end].join("::")));
        let is_cpu_specific = names[1] == "arch" && names.len() > 3;
        !is_cpu_specific
            && *version > Version::new(1, 0, 0)
            && parents.all(|parent| *version > *parent)
    });
}

/// The crates of the standard library by name.
struct Library(BTreeMap<String, Docs>);

struct Docs {
    json: Crate,
    /// The items of this crate by path. An ambiguous path has several.
    ids: HashMap<(Vec<String>, ItemKind), Vec<Id>>,
}

/// An item together with the crate whose JSON describes it.
#[derive(Clone, Copy)]
struct Node<'a> {
    docs: &'a Docs,
    item: &'a Item,
}

impl Library {
    fn load(paths: &[PathBuf]) -> anyhow::Result<Self> {
        #[derive(Deserialize)]
        struct Header {
            format_version: u32,
        }

        let mut crates = BTreeMap::new();
        for path in paths {
            let text = read(path)?;
            let invalid = || format!("invalid rustdoc JSON {}", path.display());
            // Other formats may not even parse, so check the version on its own.
            let format = serde_json::from_str::<Header>(&text)
                .with_context(invalid)?
                .format_version;
            if format != FORMAT_VERSION {
                bail!(
                    "{} uses rustdoc JSON format {format}, but only {FORMAT_VERSION} is supported",
                    path.display()
                );
            }
            let json: Crate = serde_json::from_str(&text).with_context(invalid)?;
            let root = json.index.get(&json.root).and_then(|r| r.name.clone());
            let name = root.with_context(invalid)?;

            let mut ids: HashMap<_, Vec<Id>> = HashMap::new();
            for (id, summary) in json.paths.iter().filter(|(_, s)| s.crate_id == 0) {
                ids.entry((summary.path.clone(), summary.kind))
                    .or_default()
                    .push(*id);
            }
            crates.insert(name, Docs { json, ids });
        }
        Ok(Library(crates))
    }

    /// Lists every stable public path with the version that made it available.
    fn apis(&self) -> BTreeMap<String, Version> {
        let mut apis = BTreeMap::new();
        for (name, docs) in &self.0 {
            if let Some(item) = docs.json.index.get(&docs.json.root) {
                let mut walker = Walker {
                    library: self,
                    apis: &mut apis,
                    open: Vec::new(),
                };
                walker.children(Node { docs, item }, name, item);
            }
        }
        apis
    }

    /// Finds the item `id` that `docs` refers to, which may be in another crate.
    fn find<'a>(&'a self, docs: &'a Docs, id: Id) -> Option<Node<'a>> {
        if let Some(item) = docs.json.index.get(&id).filter(|item| item.crate_id == 0) {
            return Some(Node { docs, item });
        }
        let summary = docs.json.paths.get(&id)?;
        let name = &docs.json.external_crates.get(&summary.crate_id)?.name;
        let docs = self.0.get(name)?;
        let [id] = docs.ids.get(&(summary.path.clone(), summary.kind))?[..] else {
            return None;
        };
        let item = docs.json.index.get(&id)?;
        Some(Node { docs, item })
    }
}

struct Walker<'a> {
    library: &'a Library,
    apis: &'a mut BTreeMap<String, Version>,
    /// The modules, enums and glob imports being visited. Modules can contain
    /// themselves through re-exports.
    open: Vec<*const Item>,
}

impl<'a> Walker<'a> {
    /// The lowest version wins if a path has several.
    fn add(&mut self, path: &str, version: Version) {
        let known = self.apis.entry(path.to_string()).or_insert(version.clone());
        if version < *known {
            *known = version;
        }
    }

    /// Adds what a glob import of `node` would bring into `path`. Associated
    /// functions and constants are left out: on an older Rust, the same path can
    /// name an item of an extension trait. `opener` is what led here, either the
    /// node itself or a glob import, and is followed only once at a time.
    fn children(&mut self, node: Node<'a>, path: &str, opener: &Item) {
        let ids = match &node.item.inner {
            ItemEnum::Module(module) => &module.items,
            ItemEnum::Enum(item) => &item.variants,
            _ => return,
        };
        // The rustdoc JSON only has the current imports of the prelude. Some are
        // newer than the names they provide: `Clone` has 1.38 instead of 1.0.
        if path.ends_with("::prelude::v1") {
            return;
        }
        let key: *const Item = opener;
        if !self.open.contains(&key) {
            self.open.push(key);
            self.items(node.docs, ids, path);
            self.open.pop();
        }
    }

    fn items(&mut self, docs: &'a Docs, ids: &[Id], parent: &str) {
        for id in ids {
            if let Some(item) = docs.json.index.get(id) {
                self.item(Node { docs, item }, parent);
            }
        }
    }

    fn item(&mut self, node: Node<'a>, parent: &str) {
        // Variants have the default visibility.
        let public = matches!(
            node.item.visibility,
            Visibility::Public | Visibility::Default
        );
        let Some(version) = stable_since(node.item).filter(|_| public) else {
            return;
        };
        if let ItemEnum::Use(import) = &node.item.inner {
            let Some(target) = import.id.and_then(|id| self.library.find(node.docs, id)) else {
                return;
            };
            if import.is_glob {
                self.children(target, parent, node.item);
            } else if stable_since(target.item).is_some() {
                // The re-export has its own version. An item that moved to
                // another crate is often older here than at its new place.
                let path = format!("{parent}::{}", import.name);
                self.add(&path, version);
                self.children(target, &path, target.item);
            }
            return;
        }
        let Some(name) = &node.item.name else {
            return;
        };
        if matches!(node.item.inner, ItemEnum::Primitive(_)) {
            return;
        }
        let path = format!("{parent}::{name}");
        self.add(&path, version);
        self.children(node, &path, node.item);
    }
}

/// Returns `None` for unstable items and for unknown versions.
fn stable_since(item: &Item) -> Option<Version> {
    match &item.stability.as_ref()?.level {
        StabilityLevel::Stable { since } => Version::parse(since.as_ref()?).ok(),
        StabilityLevel::Unstable => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn assert_pruned(apis: &[(&str, &str)], expected: &[&str]) {
        let entry = |(path, version): &(&str, &str)| {
            let version = Version::parse(version).unwrap();
            (path.to_string(), version)
        };
        let mut apis: BTreeMap<_, _> = apis.iter().map(entry).collect();
        prune(&mut apis);
        assert_eq!(apis.keys().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn keeps_only_items_newer_than_their_parents() {
        assert_pruned(
            &[
                ("std::a", "1.30.0"),
                ("std::a::Newer", "1.40.0"),
                ("std::a::Newer::Between", "1.35.0"),
                ("std::a::Older", "1.20.0"),
                ("std::a::Older::Between", "1.25.0"),
                ("std::a::Older::Newest", "1.50.0"),
                ("std::a::Same", "1.30.0"),
                // Not a child of `std::a`.
                ("std::ab", "1.10.0"),
            ],
            &[
                "std::a",
                "std::a::Newer",
                "std::a::Older::Newest",
                "std::ab",
            ],
        );
    }

    #[test]
    fn removes_items_of_the_first_release() {
        assert_pruned(
            &[("std::vec", "1.0.0"), ("std::vec::Splice", "1.21.0")],
            &["std::vec::Splice"],
        );
    }

    #[test]
    fn removes_cpu_specific_items() {
        assert_pruned(
            &[
                ("core::arch", "1.27.0"),
                ("core::arch::aarch64", "1.59.0"),
                ("core::arch::aarch64::vadd_s8", "1.60.0"),
                ("core::arch::asm", "1.59.0"),
                ("std::arch::x86_64::_mm512_abs_epi32", "1.89.0"),
                ("std::other::arch::New", "1.89.0"),
            ],
            &[
                "core::arch",
                "core::arch::aarch64",
                "core::arch::asm",
                "std::other::arch::New",
            ],
        );
    }
}

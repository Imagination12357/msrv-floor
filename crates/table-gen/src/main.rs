//! Generates `table.toml` from the rustdoc JSON of the standard library and the
//! list of accepted language features.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail, ensure};
use cargo_msrv_floor::rules::RULES;
use cargo_msrv_floor::{Table, Version};
use clap::Parser;
use rustdoc_types::{Crate, FORMAT_VERSION, Id, Item, ItemEnum, ItemKind};
use rustdoc_types::{StabilityLevel, Visibility};
use serde::Deserialize;

/// Prints the new language features that have no detection rule.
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
        Table::parse(&read(&args.out)?)
            .with_context(|| format!("invalid table {}", args.out.display()))?
            .features
    } else {
        HashMap::new()
    };

    let features = accepted_features(&read(&args.accepted)?);
    ensure!(
        !features.is_empty(),
        "no features found in {}",
        args.accepted.display()
    );
    let library = Library::load(&args.json)?;
    fs::write(&args.out, render(&args.rust, &features, &library.apis()))?;

    for name in features.keys() {
        if !previous.contains_key(name) && !RULES.contains(&name.as_str()) {
            println!("{name}");
        }
    }
    Ok(())
}

fn read(path: &Path) -> anyhow::Result<String> {
    fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))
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
                walker.children(Node { docs, item }, name);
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
    /// The items whose children are being visited. Modules can contain themselves
    /// through re-exports.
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

    /// Adds everything that can be named through `node`, which is at `path`.
    fn children(&mut self, node: Node<'a>, path: &str) {
        let key: *const Item = node.item;
        if self.open.contains(&key) {
            return;
        }
        self.open.push(key);
        self.names(node, path);
        let impls = match &node.item.inner {
            ItemEnum::Struct(item) => &item.impls[..],
            ItemEnum::Enum(item) => &item.impls,
            ItemEnum::Union(item) => &item.impls,
            _ => &[],
        };
        for id in impls {
            let item = node.docs.json.index.get(id).map(|item| &item.inner);
            let Some(ItemEnum::Impl(block)) = item else {
                continue;
            };
            // Trait items are not inherent, and are named through the trait.
            if block.trait_.is_none() {
                self.items(node.docs, &block.items, path);
            }
        }
        self.open.pop();
    }

    /// Adds what a glob import of `node` would bring into `path`.
    fn names(&mut self, node: Node<'a>, path: &str) {
        match &node.item.inner {
            ItemEnum::Module(module) => self.items(node.docs, &module.items, path),
            ItemEnum::Enum(item) => self.items(node.docs, &item.variants, path),
            _ => {}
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
                let key: *const Item = node.item;
                if !self.open.contains(&key) {
                    self.open.push(key);
                    self.names(target, parent);
                    self.open.pop();
                }
            } else if stable_since(target.item).is_some() {
                // The re-export has its own version. An item that moved to
                // another crate is often older here than at its new place.
                let path = format!("{parent}::{}", import.name);
                self.add(&path, version);
                self.children(target, &path);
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
        self.children(node, &path);
    }
}

/// Returns `None` for unstable items and for unknown versions.
fn stable_since(item: &Item) -> Option<Version> {
    match &item.stability.as_ref()?.level {
        StabilityLevel::Stable { since } => Version::parse(since.as_ref()?).ok(),
        StabilityLevel::Unstable => None,
    }
}

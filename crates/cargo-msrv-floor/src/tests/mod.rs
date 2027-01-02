use super::*;

mod analysis;
mod project;
mod rules;
mod toolchains;
mod walk;

#[test]
fn cli_defaults_top_to_ten() {
    let Cargo::MsrvFloor(args) = Cargo::parse_from(["cargo", "msrv-floor"]);
    assert_eq!(args.top, 10);
    assert!(!args.relax_deps);
    assert_eq!(args.manifest_path, None);
}

//! Checks that the places that name the version agree.

use std::fs;
use std::path::Path;

use memotide::update::target;

#[test]
fn the_changelog_describes_the_current_version() {
    let version = env!("CARGO_PKG_VERSION");
    let changelog = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("CHANGELOG.md")).unwrap();
    assert!(changelog.contains(&format!("\n## [{version}] - ")), "no section for {version}");
    assert!(changelog.contains(&format!("\n[{version}]: ")), "no link for {version}");
}

#[test]
fn updates_look_for_the_archives_that_the_release_builds() {
    let workflow = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/release.yml");
    let workflow = fs::read_to_string(workflow).unwrap();
    assert!(workflow.contains(&format!("target: {},", target().unwrap())));
    assert!(workflow.contains("folder=\"memotide-$TARGET\""));
    assert!(workflow.contains("\"$folder.zip\"") && workflow.contains("\"$folder.tar.gz\""));
}

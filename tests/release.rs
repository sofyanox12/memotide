//! Checks that the places that name the version agree.

use std::fs;
use std::path::Path;

#[test]
fn the_changelog_describes_the_current_version() {
    let version = env!("CARGO_PKG_VERSION");
    let changelog = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("CHANGELOG.md")).unwrap();
    assert!(changelog.contains(&format!("\n## [{version}] - ")), "no section for {version}");
    assert!(changelog.contains(&format!("\n[{version}]: ")), "no link for {version}");
}

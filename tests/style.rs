//! Checks the limit of three indentation levels.

use std::fs;
use std::path::Path;

const MAX_INDENT: usize = 3 * 4;

#[test]
fn no_source_line_is_indented_deeper_than_three_levels() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for folder in ["src", "src/import", "src/setup", "tests", "tests/common"] {
        let entries = fs::read_dir(root.join(folder)).unwrap().map(|entry| entry.unwrap().path());
        entries
            .filter(|path| path.extension().is_some_and(|kind| kind == "rs"))
            .for_each(|path| check(&path));
    }
}

fn check(path: &Path) {
    let source = fs::read_to_string(path).unwrap();
    for (index, line) in source.lines().enumerate() {
        let indent = line.len() - line.trim_start().len();
        assert!(indent <= MAX_INDENT, "{}:{} is indented {indent} spaces", path.display(), index + 1);
    }
}

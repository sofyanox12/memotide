//! Reads one memory per file when it has front matter, otherwise one per list item or paragraph.

use super::Entry;

const FENCE: &str = "---";
const BULLETS: [&str; 3] = ["- ", "* ", "+ "];

pub fn read(content: &str) -> Vec<Entry> {
    let entries = match front_matter(content) {
        Some((header, body)) => vec![topic(header, body)],
        None => blocks(content),
    };
    entries.into_iter().filter(|entry| !entry.text.is_empty()).collect()
}

fn front_matter(content: &str) -> Option<(&str, &str)> {
    let rest = content.trim_start().strip_prefix(FENCE)?.strip_prefix(['\n', '\r'])?;
    let (header, body) = rest.split_once("\n---")?;
    Some((header, body.trim_start_matches('-')))
}

fn topic(header: &str, body: &str) -> Entry {
    let field = |names: &[&str]| {
        let pairs = header.lines().filter_map(|line| line.trim().split_once(':'));
        let values = pairs.filter(|(name, _)| names.contains(name)).map(|(_, value)| value);
        values.map(|value| value.trim().trim_matches(['"', '\''])).find(|value| !value.is_empty())
    };
    let body = body.trim();
    let summary = field(&["description"]).filter(|summary| !body.contains(summary));
    Entry {
        text: summary.into_iter().chain([body]).collect::<Vec<_>>().join("\n\n").trim().to_owned(),
        kind: field(&["type", "kind"]).map(str::to_owned),
        source: field(&["name", "title"]).map(str::to_owned),
        created_at: field(&["created", "created_at", "date", "modified"]).map(str::to_owned),
        ..Entry::default()
    }
}

fn blocks(content: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut heading = None;
    let mut continues = false;
    for line in content.lines().filter(|line| !line.trim_start().starts_with("```")) {
        if let Some(title) = line.strip_prefix('#') {
            heading = Some(title.trim_start_matches('#').trim());
            continues = false;
            continue;
        }
        if line.trim().is_empty() {
            continues = false;
            continue;
        }
        let bullet = BULLETS.iter().find_map(|bullet| line.strip_prefix(bullet));
        let line = bullet.unwrap_or(line);
        let label = labelled(line);
        if !continues || bullet.is_some() || label.is_some() {
            entries.push(block(label.map(|(date, _)| date), heading));
        }
        continues = true;
        append(&mut entries, label.map_or(line, |(_, text)| text));
    }
    entries.retain(|entry| !is_pointer(&entry.text));
    entries
}

fn block(date: Option<&str>, heading: Option<&str>) -> Entry {
    let tags = heading.into_iter().map(str::to_owned).collect();
    Entry { created_at: date.map(str::to_owned), tags, ..Entry::default() }
}

fn append(entries: &mut [Entry], line: &str) {
    let Some(entry) = entries.last_mut() else { return };
    if !entry.text.is_empty() {
        entry.text.push('\n');
    }
    entry.text.push_str(line.trim_end());
}

/// Splits `[date] - text`, the layout chat assistants are asked to export. The date may be a
/// placeholder such as `unknown`, which later fails to parse and leaves the memory undated.
fn labelled(line: &str) -> Option<(&str, &str)> {
    let (date, rest) = line.trim_start().strip_prefix('[')?.split_once(']')?;
    let text = rest.trim_start().strip_prefix(['-', ':', '\u{2013}', '\u{2014}'])?;
    Some((date, text.trim_start()))
}

/// An index line such as `[Title](file.md)` only points at a memory stored elsewhere.
fn is_pointer(text: &str) -> bool {
    text.starts_with('[') && text.contains(".md)")
}

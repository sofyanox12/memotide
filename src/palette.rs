//! The colors of the icon, for output that people read. They come from the 256-color set, which
//! more terminals support than exact values. Nothing is colored when the output is not a
//! terminal or `NO_COLOR` is set.

use clap::builder::styling::{Ansi256Color, Style as HelpStyle, Styles};
use dialoguer::console::{Style, StyledObject, style};
use dialoguer::theme::ColorfulTheme;

const LOGO: &str = include_str!("logo.txt");
const SUN: u8 = 221;
const WAVES: [u8; 3] = [116, 73, ACCENT];
/// Dark enough for white backgrounds and light enough for black ones.
const ACCENT: u8 = 30;

/// The icon as text.
pub fn logo() -> String {
    let colors = [SUN].into_iter().chain(WAVES);
    let lines = LOGO.lines().zip(colors).map(|(line, color)| style(line).color256(color).to_string());
    lines.collect::<Vec<_>>().join("\n")
}

pub fn accent(text: &str) -> StyledObject<&str> {
    style(text).color256(ACCENT).bold()
}

pub fn help() -> Styles {
    let accent = HelpStyle::new().fg_color(Some(Ansi256Color(ACCENT).into()));
    Styles::styled().header(accent.bold()).usage(accent.bold()).literal(accent)
}

pub fn prompts() -> ColorfulTheme {
    let accent = Style::new().for_stderr().color256(ACCENT);
    let sun = Style::new().for_stderr().color256(SUN);
    ColorfulTheme {
        prompt_prefix: sun.apply_to("?".to_owned()),
        success_prefix: accent.apply_to("*".to_owned()),
        success_suffix: accent.apply_to("-".to_owned()),
        values_style: accent.clone(),
        active_item_style: accent.clone(),
        active_item_prefix: accent.apply_to(">".to_owned()),
        checked_item_prefix: accent.apply_to("[x]".to_owned()),
        unchecked_item_prefix: Style::new().for_stderr().dim().apply_to("[ ]".to_owned()),
        ..ColorfulTheme::default()
    }
}

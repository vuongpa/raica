use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

pub const INTERFACE_FONT_SIZES: RangeInclusive<u8> = 11..=18;
pub const EDITOR_FONT_SIZES: RangeInclusive<u8> = 10..=22;
pub const GRID_FONT_SIZES: RangeInclusive<u8> = 10..=18;
pub const CORNER_RADII: [u8; 5] = [0, 2, 4, 6, 8];
pub const TAB_WIDTHS: [u8; 3] = [2, 4, 8];
pub const ROWS_PER_LOAD: [u32; 4] = [100, 200, 500, 1_000];
pub const NULL_TEXT_LIMIT: usize = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Accent {
    #[default]
    #[serde(alias = "Blue")]
    Ink,
    Teal,
    Green,
    Violet,
    Graphite,
}

impl Accent {
    pub const ALL: [Accent; 5] = [
        Accent::Ink,
        Accent::Teal,
        Accent::Green,
        Accent::Violet,
        Accent::Graphite,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Density {
    #[default]
    Compact,
    Comfortable,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TreeSide {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineSpacing {
    #[default]
    Tight,
    Medium,
    Loose,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeywordCase {
    #[default]
    Upper,
    Lower,
    Keep,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GridFont {
    #[default]
    Interface,
    Code,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GridLines {
    #[default]
    Both,
    Horizontal,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InterfaceSettings {
    pub accent: Accent,
    pub font: Option<String>,
    pub font_size: u8,
    pub density: Density,
    pub radius: u8,
}

impl Default for InterfaceSettings {
    fn default() -> Self {
        Self {
            accent: Accent::default(),
            font: None,
            font_size: 14,
            density: Density::default(),
            radius: 6,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TreeSettings {
    pub font_size: u8,
    pub side: TreeSide,
    pub row_counts: bool,
}

impl Default for TreeSettings {
    fn default() -> Self {
        Self {
            font_size: 14,
            side: TreeSide::default(),
            row_counts: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub font: Option<String>,
    pub font_size: u8,
    pub spacing: LineSpacing,
    pub tab_width: u8,
    pub wrap: bool,
    pub line_numbers: bool,
    pub suggest: bool,
    pub keyword_case: KeywordCase,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            font: None,
            font_size: 12,
            spacing: LineSpacing::default(),
            tab_width: 2,
            wrap: true,
            line_numbers: true,
            suggest: true,
            keyword_case: KeywordCase::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridSettings {
    pub font: GridFont,
    pub font_size: u8,
    pub density: Density,
    pub stripes: bool,
    pub lines: GridLines,
    pub null_text: String,
    pub rows_per_load: u32,
}

impl Default for GridSettings {
    fn default() -> Self {
        Self {
            font: GridFont::default(),
            font_size: 12,
            density: Density::default(),
            stripes: true,
            lines: GridLines::default(),
            null_text: "[NULL]".into(),
            rows_per_load: 200,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSettings {
    pub status_bar: bool,
    pub reopen_tabs: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            status_bar: true,
            reopen_tabs: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub interface: InterfaceSettings,
    pub tree: TreeSettings,
    pub editor: EditorSettings,
    pub grid: GridSettings,
    pub window: WindowSettings,
}

fn within(value: u8, range: RangeInclusive<u8>) -> u8 {
    value.clamp(*range.start(), *range.end())
}

fn offered<T: PartialEq + Copy>(value: T, choices: &[T], fallback: T) -> T {
    if choices.contains(&value) {
        value
    } else {
        fallback
    }
}

impl Settings {
    pub fn sanitized(mut self) -> Self {
        let defaults = Settings::default();
        self.interface.font_size = within(self.interface.font_size, INTERFACE_FONT_SIZES);
        self.interface.radius = offered(
            self.interface.radius,
            &CORNER_RADII,
            defaults.interface.radius,
        );
        self.tree.font_size = within(self.tree.font_size, INTERFACE_FONT_SIZES);
        self.editor.font_size = within(self.editor.font_size, EDITOR_FONT_SIZES);
        self.editor.tab_width = offered(
            self.editor.tab_width,
            &TAB_WIDTHS,
            defaults.editor.tab_width,
        );
        self.grid.font_size = within(self.grid.font_size, GRID_FONT_SIZES);
        self.grid.rows_per_load = offered(
            self.grid.rows_per_load,
            &ROWS_PER_LOAD,
            defaults.grid.rows_per_load,
        );
        self.grid.null_text = self
            .grid
            .null_text
            .chars()
            .filter(|character| !character.is_control())
            .take(NULL_TEXT_LIMIT)
            .collect();
        if self.grid.null_text.trim().is_empty() {
            self.grid.null_text = defaults.grid.null_text;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_every_value_that_can_be_chosen() {
        let mut settings = Settings::default();
        assert_eq!(settings.clone().sanitized(), settings);
        settings.interface.font_size = 18;
        settings.interface.radius = 4;
        settings.tree.font_size = 11;
        settings.editor.font_size = 22;
        settings.editor.tab_width = 8;
        settings.grid.font_size = 10;
        settings.grid.rows_per_load = 1_000;
        settings.grid.null_text = "∅".into();
        assert_eq!(settings.clone().sanitized(), settings);
    }

    #[test]
    fn brings_hand_edited_values_back_into_range() {
        let mut settings = Settings::default();
        settings.interface.font_size = 200;
        settings.interface.radius = 9;
        settings.tree.font_size = 0;
        settings.editor.font_size = 3;
        settings.editor.tab_width = 0;
        settings.grid.font_size = 40;
        settings.grid.rows_per_load = 0;
        settings.grid.null_text = "a\nb".repeat(40);
        let settings = settings.sanitized();
        assert_eq!(settings.interface.font_size, 18);
        assert_eq!(settings.interface.radius, 6);
        assert_eq!(settings.tree.font_size, 11);
        assert_eq!(settings.editor.font_size, 10);
        assert_eq!(settings.editor.tab_width, 2);
        assert_eq!(settings.grid.font_size, 18);
        assert_eq!(settings.grid.rows_per_load, 200);
        assert_eq!(settings.grid.null_text, "ab".repeat(10));
    }

    #[test]
    fn never_shows_a_missing_value_as_nothing() {
        let mut settings = Settings::default();
        settings.grid.null_text = "  ".into();
        assert_eq!(settings.sanitized().grid.null_text, "[NULL]");
    }
}

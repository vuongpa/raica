use gpui::{FontWeight, Pixels, SharedString, TextRun, Window, px};

use super::source::{Column, TableSource};
use crate::theme::{Theme, size};

const SAMPLED_ROWS: usize = 200;
const SHOWN_CHARACTERS: usize = 240;

pub(super) fn display_text(text: &SharedString) -> SharedString {
    let long = text.chars().nth(SHOWN_CHARACTERS).is_some();
    if !long && !text.chars().any(char::is_control) {
        return text.clone();
    }
    let mut shown: String = text
        .chars()
        .take(SHOWN_CHARACTERS)
        .map(|character| match character {
            '\n' => '↵',
            other if other.is_control() => ' ',
            other => other,
        })
        .collect();
    if long {
        shown.push('…');
    }
    shown.into()
}

fn text_width(
    text: SharedString,
    font_size: Pixels,
    weight: FontWeight,
    theme: &Theme,
    window: &Window,
) -> Pixels {
    if text.is_empty() {
        return px(0.);
    }
    let mut font = window.text_style().font();
    font.family = theme.font.clone();
    font.weight = weight;
    let run = TextRun {
        len: text.len(),
        font,
        color: Default::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text, font_size, &[run], None)
        .width
}

fn header_width(column: &Column, theme: &Theme, window: &Window) -> Pixels {
    let title = text_width(
        column.title.clone(),
        size::FONT,
        FontWeight::SEMIBOLD,
        theme,
        window,
    );
    let detail = column.detail.clone().map_or(px(0.), |detail| {
        size::ICON_GAP + text_width(detail, size::SMALL_FONT, FontWeight::NORMAL, theme, window)
    });
    let icon = column
        .icon
        .map_or(px(0.), |_| size::SMALL_ICON + size::ICON_GAP);
    let sort = size::SMALL_ICON + size::ICON_GAP * 2.;
    title + detail + icon + sort + size::HEADER_PADDING * 2. + size::MARKER
}

fn content_width<S: TableSource>(
    source: &S,
    row: usize,
    column: usize,
    theme: &Theme,
    window: &Window,
) -> Pixels {
    let cell = source.cell(row, column);
    let link = cell.link && cell.text.is_some();
    let text = cell
        .text
        .map_or_else(|| source.null_text(), |text| display_text(&text));
    let width = text_width(text, size::FONT, FontWeight::NORMAL, theme, window);
    let icon = if link {
        size::SMALL_ICON + size::ICON_GAP
    } else {
        px(0.)
    };
    width + icon + size::CELL_PADDING * 2. + size::MARKER
}

fn bounded(width: Pixels) -> Pixels {
    width
        .ceil()
        .max(size::COLUMN_AUTO_MIN)
        .min(size::COLUMN_AUTO_MAX)
}

pub(super) fn cell_width<S: TableSource>(
    source: &S,
    row: usize,
    column: usize,
    theme: &Theme,
    window: &Window,
) -> Pixels {
    bounded(content_width(source, row, column, theme, window))
}

pub(super) fn column_width<S: TableSource>(
    source: &S,
    column: usize,
    theme: &Theme,
    window: &Window,
) -> Pixels {
    let cells = (0..source.row_count().min(SAMPLED_ROWS))
        .map(|row| content_width(source, row, column, theme, window))
        .fold(px(0.), Pixels::max);
    bounded(header_width(&source.column(column), theme, window).max(cells))
}

pub(super) fn row_number_width<S: TableSource>(
    source: &S,
    theme: &Theme,
    window: &Window,
) -> Pixels {
    let last = source.row_count().saturating_sub(1);
    let label = if source.row_count() == 0 {
        SharedString::default()
    } else {
        source.row_label(last)
    };
    let width = text_width(label, size::FONT, FontWeight::NORMAL, theme, window);
    (width + size::CELL_PADDING * 2.)
        .ceil()
        .max(size::ROW_NUMBER_WIDTH)
}

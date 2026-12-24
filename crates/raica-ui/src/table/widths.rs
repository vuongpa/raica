use gpui::{App, FontWeight, Pixels, SharedString, TextRun, Window, px};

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
    cx: &App,
    window: &Window,
) -> Pixels {
    if text.is_empty() {
        return px(0.);
    }
    let mut font = window.text_style().font();
    font.family = Theme::of(cx).grid_font();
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

fn header_width(column: &Column, cx: &App, window: &Window) -> Pixels {
    let title = text_width(
        column.title.clone(),
        size::grid_font(cx),
        FontWeight::SEMIBOLD,
        cx,
        window,
    );
    let detail = column.detail.clone().map_or(px(0.), |detail| {
        let small = size::grid_small_font(cx);
        size::ICON_GAP + text_width(detail, small, FontWeight::NORMAL, cx, window)
    });
    let icon = column
        .icon
        .map_or(px(0.), |_| size::grid_small_icon(cx) + size::ICON_GAP);
    let sort = size::grid_small_icon(cx) + size::ICON_GAP * 2.;
    title + detail + icon + sort + size::HEADER_PADDING * 2. + size::MARKER
}

fn content_width<S: TableSource>(
    source: &S,
    row: usize,
    column: usize,
    cx: &App,
    window: &Window,
) -> Pixels {
    let cell = source.cell(row, column);
    let link = cell.link && cell.text.is_some();
    let text = cell
        .text
        .map_or_else(|| null_text(source, cx), |text| display_text(&text));
    let width = text_width(text, size::grid_font(cx), FontWeight::NORMAL, cx, window);
    let icon = if link {
        size::grid_small_icon(cx) + size::ICON_GAP
    } else {
        px(0.)
    };
    width + icon + size::CELL_PADDING * 2. + size::MARKER
}

fn bounded(width: Pixels, cx: &App) -> Pixels {
    width
        .ceil()
        .max(size::column_auto_min(cx))
        .min(size::column_auto_max(cx))
}

pub(super) fn null_text<S: TableSource>(source: &S, cx: &App) -> SharedString {
    source
        .null_text()
        .unwrap_or_else(|| Theme::of(cx).settings.grid.null_text.clone().into())
}

pub(super) fn cell_width<S: TableSource>(
    source: &S,
    row: usize,
    column: usize,
    cx: &App,
    window: &Window,
) -> Pixels {
    bounded(content_width(source, row, column, cx, window), cx)
}

pub(super) fn column_width<S: TableSource>(
    source: &S,
    column: usize,
    cx: &App,
    window: &Window,
) -> Pixels {
    let cells = (0..source.row_count().min(SAMPLED_ROWS))
        .map(|row| content_width(source, row, column, cx, window))
        .fold(px(0.), Pixels::max);
    let header = header_width(&source.column(column), cx, window);
    bounded(header.max(cells), cx)
}

pub(super) fn row_number_width<S: TableSource>(source: &S, cx: &App, window: &Window) -> Pixels {
    let last = source.row_count().saturating_sub(1);
    let label = if source.row_count() == 0 {
        SharedString::default()
    } else {
        source.row_label(last)
    };
    let width = text_width(label, size::grid_font(cx), FontWeight::NORMAL, cx, window);
    (width + size::CELL_PADDING * 2.)
        .ceil()
        .max(size::row_number_width(cx))
}

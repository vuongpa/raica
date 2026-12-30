use gpui::{App, Pixels, Point, point, px};
use kiki_style::rules;
use raica_domain::{Density, LineSpacing, Settings};

use super::Theme;

pub const BORDER: Pixels = px(1.);
pub const MARKER: Pixels = px(2.);
pub const TAB_MARKER: Pixels = px(3.);
pub const DOT: Pixels = px(7.);
pub const GAP: Pixels = px(6.);
pub const ICON_GAP: Pixels = px(rules::spacing::SM);
pub const BAR_GAP: Pixels = px(rules::spacing::XS);
pub const TIGHT_GAP: Pixels = px(2.);
pub const PADDING: Pixels = px(rules::spacing::MD);
pub const GHOST_PADDING: Pixels = px(rules::spacing::XS);
pub const CELL_PADDING: Pixels = px(rules::spacing::SM);
pub const HEADER_PADDING: Pixels = px(rules::spacing::MD);
pub const FIELD_PADDING: Pixels = px(rules::spacing::SM);
pub const PANEL_PADDING: Pixels = px(rules::spacing::XL);
pub const TAB_PADDING: Pixels = px(rules::spacing::MD);
pub const INDENT: Pixels = px(14.);
pub const TREE_PADDING: Pixels = px(rules::spacing::XS);
pub const SEPARATOR_MARGIN: Pixels = px(rules::spacing::XS);
pub const SPLIT: Pixels = px(5.);
pub const SCROLLBAR: Pixels = px(10.);
pub const SCROLLBAR_THUMB: Pixels = px(6.);
pub const MENU_ITEM_PADDING: Pixels = px(10.);
pub const BUTTON_PADDING: Pixels = px(13.);
pub const INPUT_PADDING: Pixels = px(9.);
pub const DIALOG_PADDING: Pixels = px(18.);
pub const DIALOG_GAP: Pixels = px(9.);
pub const COMPLETION_ROWS: usize = 10;
pub const WINDOW_MIN_WIDTH: Pixels = px(960.);
pub const WINDOW_MIN_HEIGHT: Pixels = px(600.);
pub const COLUMN_MIN_WIDTH: Pixels = px(40.);
pub const COLUMN_HANDLE: Pixels = px(7.);
pub const RESIZE_EDGE: Pixels = px(5.);
pub const RESIZE_CORNER: Pixels = px(12.);
pub const TRAFFIC_LIGHTS: Pixels = px(80.);
pub const SHEET_PRIORITY: usize = 500;
pub const TOAST_PRIORITY: usize = usize::MAX / 8;
pub const SNAP_MARGIN: Pixels = px(4.);
pub const TRAFFIC_LIGHT_X: Pixels = px(12.);
pub const TRAFFIC_LIGHT_Y: Pixels = px(10.);
const TRAFFIC_LIGHT_HEIGHT: f32 = 16.;
const TITLE_BAR_PADDING: f32 = 7.;

const BASE: f32 = 12.;
const COMFORTABLE: f32 = 4.;
const PANEL_STEP: f32 = 16.;

fn settings(cx: &App) -> &Settings {
    &Theme::of(cx).settings
}

fn extra(density: Density) -> f32 {
    match density {
        Density::Compact => 0.,
        Density::Comfortable => COMFORTABLE,
    }
}

fn text(cx: &App) -> f32 {
    f32::from(settings(cx).interface.font_size)
}

fn tree_text(cx: &App) -> f32 {
    f32::from(settings(cx).tree.font_size)
}

fn grid_text(cx: &App) -> f32 {
    f32::from(settings(cx).grid.font_size)
}

fn editor_text(cx: &App) -> f32 {
    f32::from(settings(cx).editor.font_size)
}

fn code_text(cx: &App) -> f32 {
    text(cx) - (rules::text::UI - rules::text::CODE)
}

fn leading(size: f32) -> Pixels {
    px((size * 1.4).round())
}

fn tall(cx: &App, at_base: f32) -> Pixels {
    px(at_base + text(cx) - BASE + extra(settings(cx).interface.density))
}

fn mark(cx: &App, at_base: f32) -> Pixels {
    px(at_base + text(cx) - BASE)
}

fn wide(cx: &App, at_base: f32) -> Pixels {
    px((at_base * text(cx) / BASE).round())
}

fn grid_wide(cx: &App, at_base: f32) -> Pixels {
    px((at_base * grid_text(cx) / BASE).round())
}

pub fn font(cx: &App) -> Pixels {
    px(text(cx))
}

pub fn small_font(cx: &App) -> Pixels {
    let size = text(cx);
    px(if size <= rules::text::CODE {
        size - 0.5
    } else {
        size - 1.
    })
}

pub fn line(cx: &App) -> Pixels {
    leading(text(cx))
}

pub fn code_font(cx: &App) -> Pixels {
    px(code_text(cx))
}

pub fn code_line(cx: &App) -> Pixels {
    px((code_text(cx) * 1.36).round())
}

pub fn row(cx: &App) -> Pixels {
    tall(cx, 18.)
}

pub fn menu_item(cx: &App) -> Pixels {
    tall(cx, 19.)
}

pub fn control(cx: &App) -> Pixels {
    tall(cx, 29.)
}

pub fn bar_control(cx: &App) -> Pixels {
    tall(cx, 22.)
}

pub fn compact(cx: &App) -> Pixels {
    tall(cx, 16.)
}

pub fn menu_row(cx: &App) -> Pixels {
    tall(cx, 23.)
}

pub fn segment(cx: &App) -> Pixels {
    tall(cx, 20.)
}

pub fn toolbar(cx: &App) -> Pixels {
    tall(cx, 32.)
}

pub fn title_bar(cx: &App) -> Pixels {
    bar_control(cx) + px(TITLE_BAR_PADDING * 2.) + BORDER
}

pub fn traffic_lights(cx: &App) -> Point<Pixels> {
    let inside = f32::from(title_bar(cx) - BORDER);
    point(TRAFFIC_LIGHT_X, px((inside - TRAFFIC_LIGHT_HEIGHT) / 2.))
}

pub fn sub_bar(cx: &App) -> Pixels {
    tall(cx, 28.)
}

pub fn rail(cx: &App) -> Pixels {
    tall(cx, 28.)
}

pub fn tab_bar(cx: &App) -> Pixels {
    tall(cx, 26.)
}

pub fn tab_active(cx: &App) -> Pixels {
    tall(cx, 25.)
}

pub fn status_bar(cx: &App) -> Pixels {
    tall(cx, 20.)
}

pub fn dialog_header(cx: &App) -> Pixels {
    tall(cx, 34.)
}

pub fn window_button(cx: &App) -> Pixels {
    tall(cx, 28.)
}

pub fn toast_offset(cx: &App) -> Pixels {
    tall(cx, 54.)
}

pub fn separator(cx: &App) -> Pixels {
    tall(cx, 16.)
}

pub fn icon(cx: &App) -> Pixels {
    mark(cx, 14.)
}

pub fn small_icon(cx: &App) -> Pixels {
    mark(cx, 12.)
}

pub fn close_icon(cx: &App) -> Pixels {
    mark(cx, 11.)
}

pub fn check(cx: &App) -> Pixels {
    mark(cx, 13.)
}

pub fn menu_gutter(cx: &App) -> Pixels {
    mark(cx, 22.)
}

pub fn menu_width(cx: &App) -> Pixels {
    wide(cx, 204.)
}

pub fn menu_max_width(cx: &App) -> Pixels {
    wide(cx, 360.)
}

pub fn dialog_width(cx: &App) -> Pixels {
    wide(cx, 500.)
}

pub fn settings_width(cx: &App) -> Pixels {
    wide(cx, 580.)
}

pub fn settings_rail(cx: &App) -> Pixels {
    wide(cx, 112.)
}

pub fn settings_label(cx: &App) -> Pixels {
    wide(cx, 130.)
}

pub fn dialog_rows(cx: &App, rows: f32) -> Pixels {
    control(cx) * rows + DIALOG_GAP * (rows - 1.)
}

pub fn dialog_top(viewport: Pixels) -> Pixels {
    px((f32::from(viewport) * 0.1).round())
}

pub fn value_height(cx: &App) -> Pixels {
    wide(cx, 150.)
}

pub fn sheet_width(cx: &App) -> Pixels {
    wide(cx, 480.)
}

pub fn form_label(cx: &App) -> Pixels {
    wide(cx, 110.)
}

pub fn port_width(cx: &App) -> Pixels {
    wide(cx, 70.)
}

pub fn toast_width(cx: &App) -> Pixels {
    wide(cx, 320.)
}

pub fn tab_max_width(cx: &App) -> Pixels {
    wide(cx, 220.)
}

pub fn completion_width(cx: &App) -> Pixels {
    wide(cx, 340.)
}

pub fn select_wide(cx: &App) -> Pixels {
    wide(cx, 150.)
}

pub fn select_narrow(cx: &App) -> Pixels {
    wide(cx, 122.)
}

pub fn select_schema_narrow(cx: &App) -> Pixels {
    wide(cx, 100.)
}

pub fn select_connection(cx: &App) -> Pixels {
    wide(cx, 240.)
}

pub fn select_connection_narrow(cx: &App) -> Pixels {
    wide(cx, 180.)
}

pub fn select_min(cx: &App) -> Pixels {
    wide(cx, 56.)
}

pub fn select_mode_min(cx: &App) -> Pixels {
    wide(cx, 76.)
}

pub fn tight_window(cx: &App) -> Pixels {
    wide(cx, 760.)
}

pub fn cramped_window(cx: &App) -> Pixels {
    wide(cx, 960.)
}

pub fn compact_window(cx: &App) -> Pixels {
    wide(cx, 1240.)
}

pub fn panel_width(cx: &App) -> Pixels {
    px(272. + (text(cx) - BASE) * PANEL_STEP)
}

pub fn navigator_width(cx: &App) -> Pixels {
    px(272. + (tree_text(cx) - BASE) * PANEL_STEP)
}

pub fn tree_font(cx: &App) -> Pixels {
    px(tree_text(cx))
}

pub fn tree_small_font(cx: &App) -> Pixels {
    px(tree_text(cx) - 1.)
}

pub fn tree_line(cx: &App) -> Pixels {
    leading(tree_text(cx))
}

pub fn tree_row(cx: &App) -> Pixels {
    px(tree_text(cx) + 6. + extra(settings(cx).interface.density))
}

pub fn tree_icon(cx: &App) -> Pixels {
    px(tree_text(cx) + 2.)
}

pub fn tree_twist(cx: &App) -> Pixels {
    px(tree_text(cx) - 1.)
}

pub fn grid_font(cx: &App) -> Pixels {
    px(grid_text(cx))
}

pub fn grid_small_font(cx: &App) -> Pixels {
    px(grid_text(cx) - 1.)
}

pub fn grid_line(cx: &App) -> Pixels {
    leading(grid_text(cx))
}

pub fn grid_row(cx: &App) -> Pixels {
    px(grid_text(cx) + 6. + extra(settings(cx).grid.density))
}

pub fn grid_header(cx: &App) -> Pixels {
    px(grid_text(cx) + 7. + extra(settings(cx).grid.density))
}

pub fn grid_small_icon(cx: &App) -> Pixels {
    px(grid_text(cx))
}

pub fn column_auto_min(cx: &App) -> Pixels {
    grid_wide(cx, 72.)
}

pub fn column_auto_max(cx: &App) -> Pixels {
    grid_wide(cx, 420.)
}

pub fn row_number_width(cx: &App) -> Pixels {
    grid_wide(cx, 35.)
}

pub fn editor_font(cx: &App) -> Pixels {
    px(editor_text(cx))
}

pub fn editor_small_font(cx: &App) -> Pixels {
    px(editor_text(cx) - 1.)
}

pub fn editor_line(cx: &App) -> Pixels {
    let size = editor_text(cx);
    px(match settings(cx).editor.spacing {
        LineSpacing::Tight => size + 3.,
        LineSpacing::Medium => (size * 1.5).round(),
        LineSpacing::Loose => (size * 1.75).round(),
    })
}

pub fn gutter(cx: &App) -> Pixels {
    px((30. * editor_text(cx) / BASE).round())
}

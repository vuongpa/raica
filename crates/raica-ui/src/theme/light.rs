use gpui::{
    Background, BoxShadow, Hsla, linear_color_stop, linear_gradient, point, px, rgb, rgba,
    solid_background,
};

use super::style::{
    ControlStyle, IconColors, Palette, Shadows, Shape, SurfaceStyle, SyntaxColors, TabStyle,
    ToneColors,
};
use crate::icon::IconName;

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn alpha(hex: u32) -> Hsla {
    rgba(hex).into()
}

fn fill(hex: u32) -> Background {
    solid_background(rgb(hex))
}

fn tone(solid: u32, soft: u32, soft_text: u32, tint: u32) -> ToneColors {
    ToneColors {
        solid: color(solid),
        soft: color(soft),
        soft_text: color(soft_text),
        tint: color(tint),
    }
}

pub(super) fn shape() -> Shape {
    Shape {
        radius: px(2.),
        menu_radius: px(2.),
        menu_padding: px(3.),
        tab_radius: px(2.),
        row_radius: px(2.),
        row_inset: px(3.),
        panel_radius: px(0.),
        panel_gap: px(0.),
        panel_border: px(0.),
    }
}

fn gradient(top: u32, bottom: u32) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(rgb(top), 0.),
        linear_color_stop(rgb(bottom), 1.),
    )
}

fn shadow(color: u32, offset: f32, blur: f32, inset: bool) -> BoxShadow {
    BoxShadow {
        color: alpha(color),
        offset: point(px(0.), px(offset)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset,
    }
}

pub(super) fn shadows() -> Shadows {
    Shadows {
        control: vec![shadow(0x283c5a1a, 1., 1., false)],
        field: vec![shadow(0x283c5a1f, 1., 2., true)],
        menu: vec![shadow(0x1e325040, 3., 10., false)],
        panel: Vec::new(),
        dialog: vec![shadow(0x1e325040, 3., 10., false)],
    }
}

pub(super) fn palette() -> Palette {
    let text = color(0x2b3440);
    let accent = color(0x2f4cd6);
    let white = color(0xffffff);
    let bar_border = color(0xaebbcd);
    let highlight = gradient(0x5b95da, 0x3872bd);
    let content = SurfaceStyle {
        background: fill(0xffffff),
        text,
        secondary: color(0x50575e),
        border: color(0xc3c4c7),
        hover: alpha(0x2f74c814),
        selected: gradient(0xd9e8fb, 0xc3dbf8),
        selected_text: text,
        selected_border: color(0x8fb4e6),
        field: white,
        field_border: color(0xa8b6ca),
        monochrome_icons: false,
    };
    let frame = SurfaceStyle {
        background: fill(0xf0f0f1),
        ..content
    };
    let bar = SurfaceStyle {
        background: gradient(0xf6f9fd, 0xdde5f0),
        border: bar_border,
        ..content
    };
    let control = ControlStyle {
        background: gradient(0xffffff, 0xe6edf6),
        hover: gradient(0xffffff, 0xd9e6f6),
        text,
        border: color(0xa4b3c8),
    };
    Palette {
        canvas: content,
        content,
        frame,
        toolbar: bar,
        navigator: SurfaceStyle {
            background: fill(0xf1f5fb),
            secondary: color(0x787c82),
            border: bar_border,
            field_border: bar_border,
            ..content
        },
        tab_bar: bar,
        sub_bar: SurfaceStyle {
            background: fill(0xeef3f9),
            border: color(0xc3cede),
            ..content
        },
        footer: bar,
        header: SurfaceStyle {
            background: gradient(0xf4f7fc, 0xe2e9f3),
            border: color(0xbcc8d9),
            ..content
        },
        status_bar: SurfaceStyle {
            text: color(0x46546a),
            ..bar
        },
        menu: SurfaceStyle {
            background: fill(0xfbfcfe),
            selected: highlight,
            selected_text: white,
            field_border: color(0x8fa2bd),
            ..content
        },
        control,
        primary: ControlStyle {
            background: highlight,
            hover: gradient(0x4d87cc, 0x2f66ab),
            text: white,
            border: color(0x2f64a8),
        },
        danger_control: ControlStyle {
            text: color(0xb32d2e),
            border: color(0xb32d2e),
            ..control
        },
        tab: TabStyle {
            background: gradient(0xe9eef6, 0xdbe3ee),
            border: color(0xb7c3d4),
            text: color(0x50575e),
            line: None,
        },
        tab_active: TabStyle {
            background: fill(0xffffff),
            border: color(0xb7c3d4),
            text,
            line: Some(color(0xe8912d)),
        },
        segment: ControlStyle {
            background: fill(0xffffff),
            hover: fill(0xeef3f9),
            text,
            border: color(0x93a7c4),
        },
        segment_selected: ControlStyle {
            background: highlight,
            hover: highlight,
            text: white,
            border: color(0x93a7c4),
        },
        neutral: tone(0x646970, 0xe5e5e5, 0x454545, 0xf6f7f7),
        accent_tone: tone(0x2f4cd6, 0xdfe4fb, 0x1f338f, 0xeef1fd),
        success: tone(0x00a32a, 0xc6e1c6, 0x1e4620, 0xeef7ee),
        warning: tone(0xdba617, 0xfbdf94, 0x6c4400, 0xfcf0d4),
        danger: tone(0xb32d2e, 0xf6b7b2, 0x761919, 0xf7dede),
        content_color: white,
        stripe: color(0xf3f7fd),
        accent,
        on_accent: white,
        text_selection: alpha(0x2f74c84d),
        cell_range: alpha(0x2f74c82b),
        row_inserted: alpha(0x00a32a2e),
        row_deleted: color(0xf7dede),
        cell_edited: color(0xfcefc0),
        disabled_text: color(0xa9b2bf),
        disabled_border: color(0xdcdcde),
        grid_line: color(0xd8e0ea),
        null_text: color(0x8a97ab),
        hint: color(0x646970),
        deleted_text: color(0x8a2424),
        current_cell: color(0xd6e7fc),
        current_border: color(0x2f74c8),
        current_statement: color(0xeef1fd),
        key_icon: color(0x8a6100),
        strong_border: color(0x8fa2bd),
        split: fill(0xf0f0f1),
        tooltip_background: color(0x2b3440),
        tooltip_text: color(0xf6f9fd),
        backdrop: alpha(0x00000059),
        scrollbar_thumb: alpha(0x8fa2bdb3),
        syntax: SyntaxColors {
            keyword: accent,
            string: color(0x1c6b32),
            number: color(0x8a4b00),
            comment: color(0x646970),
            function: color(0x7a2e8e),
            type_name: color(0x00657a),
            parameter: color(0xb32d2e),
            operator: color(0x50575e),
            identifier: text,
        },
    }
}

pub(super) fn icon_colors(icon: IconName) -> Option<IconColors> {
    use IconName::*;
    let (stroke, filled) = match icon {
        Database | Server => (0x2563a8, 0xa9d1f7),
        Folder | FolderOpen => (0xb7791f, 0xfbd786),
        Table | Columns => (0x2f7d4f, 0x9ddcb4),
        View => (0x7b51b8, 0xdccbf5),
        File | FileText | Terminal | Function => (0x2b6cb0, 0xd5e8fb),
        Save => (0x2b5fa8, 0xb9d4f5),
        Lock => (0xa0660b, 0xf8d27a),
        Play | PlayScript | Plug | Plus | Commit => (0x1f8a4c, 0x7fd6a2),
        Filter => (0x2b6cb0, 0xc4ddf8),
        Unplug | Remove | Trash => (0xc2413b, 0xf6b7b2),
        Rollback => (0xc46a12, 0xfbd786),
        Refresh | ChevronsLeft | ChevronsRight | Download | Upload | Copy | SortAscending
        | SortDescending => (0x2b6cb0, 0xd5e8fb),
        Key => (0xc8900a, 0xfbdf94),
        _ => return None,
    };
    Some(IconColors {
        stroke: color(stroke),
        fill: Some(color(filled)),
    })
}

use gpui::{
    Background, BoxShadow, Hsla, linear_color_stop, linear_gradient, point, px, rgb, rgba,
    solid_background,
};

use raica_domain::Accent;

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

pub(super) fn shape(radius: f32) -> Shape {
    Shape {
        radius: px(radius),
        menu_radius: px(radius),
        menu_padding: px(3.),
        tab_radius: px(radius),
        row_radius: px(radius),
        row_inset: px(3.),
        panel_radius: px(0.),
        panel_gap: px(0.),
        panel_border: px(0.),
    }
}

struct Accented {
    accent: u32,
    highlight: (u32, u32),
    highlight_hover: (u32, u32),
    highlight_border: u32,
    selected: (u32, u32),
    selected_border: u32,
    soft: u32,
    soft_text: u32,
    tint: u32,
    current_cell: u32,
    wash: u32,
}

fn accented(accent: Accent) -> Accented {
    match accent {
        Accent::Blue => Accented {
            accent: 0x2f4cd6,
            highlight: (0x5b95da, 0x3872bd),
            highlight_hover: (0x4d87cc, 0x2f66ab),
            highlight_border: 0x2f64a8,
            selected: (0xd9e8fb, 0xc3dbf8),
            selected_border: 0x8fb4e6,
            soft: 0xdfe4fb,
            soft_text: 0x1f338f,
            tint: 0xeef1fd,
            current_cell: 0xd6e7fc,
            wash: 0x2f74c8,
        },
        Accent::Teal => Accented {
            accent: 0x0f7173,
            highlight: (0x2a9193, 0x1a7173),
            highlight_hover: (0x238486, 0x136163),
            highlight_border: 0x135c5e,
            selected: (0xd6f0ee, 0xbfe5e2),
            selected_border: 0x74bdb9,
            soft: 0xd3eeec,
            soft_text: 0x0a4e50,
            tint: 0xe8f6f5,
            current_cell: 0xd0eeeb,
            wash: 0x1d8a8c,
        },
        Accent::Green => Accented {
            accent: 0x1e7a3c,
            highlight: (0x3f9255, 0x2a7542),
            highlight_hover: (0x36854b, 0x206638),
            highlight_border: 0x226036,
            selected: (0xdcf0e0, 0xc8e6ce),
            selected_border: 0x85c095,
            soft: 0xd9efde,
            soft_text: 0x12522a,
            tint: 0xebf6ee,
            current_cell: 0xd6eedb,
            wash: 0x2f8f4e,
        },
        Accent::Violet => Accented {
            accent: 0x6941c6,
            highlight: (0x8a6fd6, 0x6a4fbb),
            highlight_hover: (0x7c61c8, 0x5b41a8),
            highlight_border: 0x533b9b,
            selected: (0xe8e1fb, 0xdacff7),
            selected_border: 0xb3a0e8,
            soft: 0xe7dffb,
            soft_text: 0x432a86,
            tint: 0xf2eefd,
            current_cell: 0xe6ddfb,
            wash: 0x7a57d1,
        },
        Accent::Graphite => Accented {
            accent: 0x475467,
            highlight: (0x727c8c, 0x535d6e),
            highlight_hover: (0x666f80, 0x454f60),
            highlight_border: 0x414a59,
            selected: (0xe3e7ed, 0xd3d9e2),
            selected_border: 0xa0a9b8,
            soft: 0xe0e4ea,
            soft_text: 0x2f3947,
            tint: 0xeff1f4,
            current_cell: 0xdbe0e9,
            wash: 0x667085,
        },
    }
}

fn washed(hex: u32, opacity: u32) -> Hsla {
    alpha((hex << 8) | opacity)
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

pub(super) fn palette(chosen: Accent) -> Palette {
    let chosen = accented(chosen);
    let text = color(0x2b3440);
    let accent = color(chosen.accent);
    let white = color(0xffffff);
    let bar_border = color(0xaebbcd);
    let highlight = gradient(chosen.highlight.0, chosen.highlight.1);
    let content = SurfaceStyle {
        background: fill(0xffffff),
        text,
        secondary: color(0x50575e),
        border: color(0xc3c4c7),
        hover: washed(chosen.wash, 0x14),
        selected: gradient(chosen.selected.0, chosen.selected.1),
        selected_text: text,
        selected_border: color(chosen.selected_border),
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
            hover: gradient(chosen.highlight_hover.0, chosen.highlight_hover.1),
            text: white,
            border: color(chosen.highlight_border),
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
        accent_tone: tone(chosen.accent, chosen.soft, chosen.soft_text, chosen.tint),
        success: tone(0x00a32a, 0xc6e1c6, 0x1e4620, 0xeef7ee),
        warning: tone(0xdba617, 0xfbdf94, 0x6c4400, 0xfcf0d4),
        danger: tone(0xb32d2e, 0xf6b7b2, 0x761919, 0xf7dede),
        content_color: white,
        stripe: color(0xf3f7fd),
        accent,
        on_accent: white,
        text_selection: washed(chosen.wash, 0x4d),
        cell_range: washed(chosen.wash, 0x2b),
        row_inserted: alpha(0x00a32a2e),
        row_deleted: color(0xf7dede),
        cell_edited: color(0xfcefc0),
        disabled_text: color(0xa9b2bf),
        disabled_border: color(0xdcdcde),
        grid_line: color(0xd8e0ea),
        null_text: color(0x8a97ab),
        hint: color(0x646970),
        deleted_text: color(0x8a2424),
        current_cell: color(chosen.current_cell),
        current_border: color(chosen.wash),
        current_statement: color(chosen.tint),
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

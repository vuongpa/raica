use gpui::{Background, Hsla, rgb, rgba, solid_background, transparent_black};

use raica_domain::Accent;

use super::style::{
    ControlStyle, IconColors, Palette, SurfaceStyle, SyntaxColors, TabStyle, ToneColors,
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

struct Accented {
    accent: u32,
    selected: u32,
    selected_border: u32,
    soft: u32,
    soft_text: u32,
    tint: u32,
}

fn accented(accent: Accent) -> Accented {
    match accent {
        Accent::Blue => Accented {
            accent: 0x8199ff,
            selected: 0x333d66,
            selected_border: 0x4a58a0,
            soft: 0x2a3358,
            soft_text: 0xc3ceff,
            tint: 0x222842,
        },
        Accent::Teal => Accented {
            accent: 0x4fd1c5,
            selected: 0x1f4a49,
            selected_border: 0x2f7a76,
            soft: 0x1e403f,
            soft_text: 0xb6ebe6,
            tint: 0x1c3232,
        },
        Accent::Green => Accented {
            accent: 0x6fcf8f,
            selected: 0x24492f,
            selected_border: 0x3c7a50,
            soft: 0x23402c,
            soft_text: 0xbfe8cb,
            tint: 0x1e3226,
        },
        Accent::Violet => Accented {
            accent: 0xb197fc,
            selected: 0x43376b,
            selected_border: 0x6a55a8,
            soft: 0x362c58,
            soft_text: 0xdcd0ff,
            tint: 0x2a2440,
        },
        Accent::Graphite => Accented {
            accent: 0xaab4c4,
            selected: 0x3d444f,
            selected_border: 0x6b7585,
            soft: 0x343a43,
            soft_text: 0xdfe3ea,
            tint: 0x2b3037,
        },
    }
}

fn washed(hex: u32, opacity: u32) -> Hsla {
    alpha((hex << 8) | opacity)
}

pub(super) fn palette(chosen: Accent) -> Palette {
    let chosen = accented(chosen);
    let text = color(0xe6e7e9);
    let accent = color(chosen.accent);
    let content = SurfaceStyle {
        background: fill(0x1d2023),
        text,
        secondary: color(0xa7aaad),
        border: color(0x3c4046),
        hover: color(0x2c3035),
        selected: fill(chosen.selected),
        selected_text: text,
        selected_border: color(chosen.selected_border),
        field: color(0x16181b),
        field_border: color(0x5c6068),
        monochrome_icons: false,
    };
    let frame = SurfaceStyle {
        background: fill(0x26292d),
        hover: color(0x33373d),
        field: color(0x1d2023),
        ..content
    };
    let control = ControlStyle {
        background: fill(0x2c3035),
        hover: fill(0x33373d),
        text,
        border: color(0x5c6068),
    };
    Palette {
        canvas: frame,
        content,
        frame,
        toolbar: frame,
        navigator: frame,
        tab_bar: frame,
        sub_bar: content,
        footer: frame,
        header: frame,
        status_bar: frame,
        menu: SurfaceStyle {
            selected: solid_background(accent),
            selected_text: color(0x10131a),
            ..frame
        },
        control,
        primary: ControlStyle {
            background: solid_background(accent),
            hover: solid_background(accent.opacity(0.88)),
            text: color(0x10131a),
            border: accent,
        },
        danger_control: ControlStyle {
            text: color(0xf08a8b),
            border: color(0xf08a8b),
            ..control
        },
        tab: TabStyle {
            background: solid_background(transparent_black()),
            border: transparent_black(),
            text: color(0xa7aaad),
            line: None,
        },
        tab_active: TabStyle {
            background: fill(0x1d2023),
            border: color(0x3c4046),
            text,
            line: Some(color(0xe8912d)),
        },
        segment: control,
        segment_selected: ControlStyle {
            background: solid_background(accent),
            hover: solid_background(accent),
            text: color(0x10131a),
            border: color(0x5c6068),
        },
        neutral: tone(0x8c8f94, 0x3a3d42, 0xd0d2d4, 0x2c3035),
        accent_tone: tone(chosen.accent, chosen.soft, chosen.soft_text, chosen.tint),
        success: tone(0x5cc77a, 0x23402a, 0xb8e0bc, 0x1f2e23),
        warning: tone(0xe5b53c, 0x4a3a14, 0xf5d68a, 0x3a3120),
        danger: tone(0xf08a8b, 0x4a2325, 0xf5b8b9, 0x3d2527),
        content_color: color(0x1d2023),
        stripe: color(0x22252a),
        accent,
        on_accent: color(0x10131a),
        text_selection: washed(chosen.accent, 0x59),
        cell_range: washed(chosen.accent, 0x33),
        row_inserted: alpha(0x5cc77a33),
        row_deleted: color(0x452a2c),
        cell_edited: color(0x453a1c),
        disabled_text: color(0x6b7076),
        disabled_border: color(0x3c4046),
        grid_line: color(0x33373d),
        null_text: color(0x8c8f94),
        hint: color(0x9ea3a8),
        deleted_text: color(0xf5b8b9),
        current_cell: color(chosen.soft),
        current_border: accent,
        current_statement: color(chosen.tint),
        key_icon: color(0xe5b53c),
        strong_border: color(0x6b7076),
        split: fill(0x26292d),
        tooltip_background: color(0x3c4046),
        tooltip_text: color(0xffffff),
        backdrop: alpha(0x00000099),
        scrollbar_thumb: alpha(0x8c8f9480),
        syntax: SyntaxColors {
            keyword: accent,
            string: color(0x8fd08f),
            number: color(0xf0b070),
            comment: color(0x8c8f94),
            function: color(0xd59be6),
            type_name: color(0x6fcfe0),
            parameter: color(0xf08a8b),
            operator: color(0xa7aaad),
            identifier: text,
        },
    }
}

pub(super) fn icon_colors(icon: IconName) -> Option<IconColors> {
    use IconName::*;
    let (stroke, filled) = match icon {
        Database | Server => (0x7fb4ee, 0x23476e),
        Folder | FolderOpen => (0xf0c060, 0x5a4416),
        Table | Columns => (0x6fd097, 0x1f4a32),
        View => (0xc3a5ee, 0x44306a),
        File | FileText | Terminal | Function | Save | Filter => (0x86bdf0, 0x22405f),
        Lock => (0xe8b44a, 0x5a4010),
        Play | PlayScript | Plug | Plus | Commit => (0x5fd08c, 0x1c4a30),
        Unplug | Remove | Trash => (0xf08a8b, 0x4a2325),
        Rollback => (0xf0a050, 0x523516),
        Refresh | ChevronsLeft | ChevronsRight | Download | Upload | Copy | SortAscending
        | SortDescending => (0x86bdf0, 0x22405f),
        Key => (0xe5b53c, 0x4a3a14),
        _ => return None,
    };
    Some(IconColors {
        stroke: color(stroke),
        fill: Some(color(filled)),
    })
}

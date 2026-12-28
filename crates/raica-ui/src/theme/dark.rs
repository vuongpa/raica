use gpui::{Background, Hsla, rgb, rgba, solid_background, transparent_black};

use kiki_style::{Color, rules};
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
    let k = kiki_style::dark();
    let chosen = accented(chosen);
    let accent_color = Color(chosen.accent);
    let accent = color(chosen.accent);
    let on_accent = color(0x10131a);
    let text = color(k.ink.0);
    let raised_hover = Color(k.popup.0).step_toward(k.ink, 1.1);
    let raised_press = Color(k.popup.0).step_toward(k.ink, 1.24);
    let content = SurfaceStyle {
        background: fill(k.surface.0),
        text,
        secondary: color(k.mute.0),
        border: color(k.line.0),
        hover: color(k.hover.0),
        selected: fill(chosen.selected),
        selected_text: text,
        selected_border: color(chosen.selected_border),
        field: color(k.frame.0),
        field_border: color(k.boxline.0),
        monochrome_icons: false,
    };
    let frame = SurfaceStyle {
        background: fill(k.frame.0),
        hover: color(k.frame.step_toward(k.ink, 1.11).0),
        field: color(k.surface.0),
        ..content
    };
    let control = ControlStyle {
        background: fill(k.popup.0),
        hover: fill(raised_hover.0),
        press: fill(raised_press.0),
        text,
        border: color(k.boxline.0),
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
            background: fill(k.popup.0),
            hover: color(raised_hover.0),
            selected: solid_background(accent),
            selected_text: on_accent,
            ..content
        },
        control,
        primary: ControlStyle {
            background: fill(chosen.accent),
            hover: fill(rules::accent_hover_dark(accent_color).0),
            press: fill(accent_color.mix(Color::WHITE, 0.24).0),
            text: on_accent,
            border: transparent_black(),
        },
        danger_control: ControlStyle {
            background: fill(k.del_soft.0),
            hover: fill(rules::danger_hover(k.del_soft, k.danger).0),
            press: fill(rules::danger_press(k.del_soft, k.danger).0),
            text: color(k.danger.0),
            border: transparent_black(),
        },
        tab: TabStyle {
            background: solid_background(transparent_black()),
            border: transparent_black(),
            text: color(k.mute.0),
            line: None,
        },
        tab_active: TabStyle {
            background: fill(k.surface.0),
            border: color(k.line.0),
            text,
            line: Some(accent),
        },
        segment: control,
        segment_selected: ControlStyle {
            background: fill(chosen.accent),
            hover: fill(rules::accent_hover_dark(accent_color).0),
            press: fill(accent_color.mix(Color::WHITE, 0.24).0),
            text: on_accent,
            border: transparent_black(),
        },
        neutral: tone(0x8c8f94, 0x3a3d42, 0xd0d2d4, 0x2c3035),
        accent_tone: tone(chosen.accent, chosen.soft, chosen.soft_text, chosen.tint),
        success: tone(0x5cc77a, 0x23402a, 0xb8e0bc, 0x1f2e23),
        warning: tone(0xe5b53c, 0x4a3a14, 0xf5d68a, 0x3a3120),
        danger: tone(k.danger.0, k.del_soft.0, 0xf5b8b9, k.banner.0),
        content_color: color(k.surface.0),
        stripe: color(k.surface.step_toward(k.ink, 1.08).0),
        accent,
        on_accent,
        text_selection: washed(chosen.accent, 0x59),
        cell_range: washed(chosen.accent, 0x33),
        row_inserted: washed(k.green.0, 0x33),
        row_deleted: color(k.del_soft.0),
        cell_edited: color(k.warn_soft.0),
        disabled_text: color(k.slate.0),
        disabled_border: color(k.line.0),
        grid_line: color(k.line.0),
        null_text: color(k.slate.0),
        hint: color(k.mute.0),
        deleted_text: color(0xf5b8b9),
        current_cell: color(chosen.soft),
        current_border: accent,
        current_statement: color(chosen.tint),
        key_icon: color(k.warn_ink.0),
        strong_border: color(k.boxline.0),
        split: fill(k.frame.0),
        tooltip_background: color(k.bubble.0),
        tooltip_text: color(0xffffff),
        backdrop: alpha(0x00000099),
        scrollbar_thumb: washed(k.slate.0, 0x99),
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

pub(super) fn kiki_style(accent: Accent) -> kiki_ui::Style {
    let k = kiki_style::dark();
    let chosen = accented(accent);
    let accent_color = Color(chosen.accent);
    kiki_ui::Style {
        surface: k.surface,
        soft: k.soft,
        hover: k.hover,
        selected: Color(chosen.selected),
        ink: k.ink,
        body: k.body,
        mute: k.mute,
        line: k.line,
        boxline: k.boxline,
        check: k.check,
        accent: accent_color,
        accent_hover: rules::accent_hover_dark(accent_color),
        on_accent: Color(0x10131a),
        danger: k.danger,
        del_soft: k.del_soft,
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
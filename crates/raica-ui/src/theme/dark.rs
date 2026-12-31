use gpui::{Background, Hsla, rgb, rgba, solid_background, transparent_black};

use kiki_style::{Color, rules};
use raica_domain::Accent;

use super::style::{ControlStyle, Palette, SurfaceStyle, SyntaxColors, TabStyle, ToneColors};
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

fn ink_accent() -> Accented {
    let k = kiki_style::dark();
    Accented {
        accent: k.accent.0,
        selected: k.selected.0,
        selected_border: k.boxline.0,
        soft: k.selected.0,
        soft_text: k.ink.0,
        tint: k.soft.0,
    }
}

fn states(chosen: Accent) -> (Color, Color) {
    let k = kiki_style::dark();
    let accent = Color(accented(chosen).accent);
    match chosen {
        Accent::Ink => (k.accent_hover, accent.mix(k.on_accent, 0.14)),
        Accent::Teal | Accent::Green | Accent::Violet | Accent::Graphite => (
            rules::accent_hover_dark(accent),
            accent.mix(Color::WHITE, 0.24),
        ),
    }
}

fn accented(accent: Accent) -> Accented {
    match accent {
        Accent::Ink => ink_accent(),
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

pub(super) fn palette(choice: Accent) -> Palette {
    let k = kiki_style::dark();
    let chosen = accented(choice);
    let accent = color(chosen.accent);
    let on_accent = color(k.on_accent.0);
    let text = color(k.ink.0);
    let raised_hover = Color(k.popup.0).step_toward(k.ink, 1.1);
    let raised_press = Color(k.popup.0).step_toward(k.ink, 1.24);
    let (accent_hover, accent_press) = states(choice);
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
            selected: fill(k.selected.0),
            ..content
        },
        control,
        primary: ControlStyle {
            background: fill(chosen.accent),
            hover: fill(accent_hover.0),
            press: fill(accent_press.0),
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
            text: color(k.mute.0),
            line: None,
        },
        tab_active: TabStyle {
            text,
            line: Some(accent),
        },
        segment: control,
        segment_selected: ControlStyle {
            background: fill(chosen.soft),
            hover: fill(Color(chosen.soft).mix(Color::WHITE, 0.1).0),
            press: fill(Color(chosen.soft).mix(Color::WHITE, 0.18).0),
            text: color(chosen.soft_text),
            border: transparent_black(),
        },
        neutral: tone(k.check.0, k.selected.0, k.ink.0, k.soft.0),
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
        disabled_text: color(k.check.0),
        grid_line: color(k.line.0),
        null_text: color(k.check.0),
        hint: color(k.mute.0),
        deleted_text: color(0xf5b8b9),
        current_cell: color(chosen.soft),
        current_border: accent,
        current_statement: color(chosen.tint),
        key_icon: color(k.warn_ink.0),
        strong_border: color(k.boxline.0),
        split: fill(k.boxline.0),
        tooltip_background: color(k.bubble.0),
        tooltip_text: color(k.toast_ink.0),
        backdrop: alpha(0x00000099),
        scrollbar_thumb: washed(k.check.0, 0x99),
        syntax: SyntaxColors {
            keyword: color(0xb197fc),
            string: color(0x8ce99a),
            number: color(0xffa94d),
            comment: color(k.check.0),
            function: color(0x74c0fc),
            type_name: color(0x66d9e8),
            parameter: color(k.danger.0),
            operator: text,
            identifier: text,
        },
    }
}

pub(super) fn kiki_style(choice: Accent) -> kiki_ui::Style {
    let k = kiki_style::dark();
    let chosen = accented(choice);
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
        accent: Color(chosen.accent),
        accent_hover: states(choice).0,
        on_accent: k.on_accent,
        danger: k.danger,
        del_soft: k.del_soft,
    }
}

pub(super) fn icon_color(icon: IconName) -> Option<Hsla> {
    use IconName::*;
    match icon {
        Unplug | Remove | Trash => Some(color(kiki_style::dark().danger.0)),
        _ => None,
    }
}

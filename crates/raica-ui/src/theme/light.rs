use gpui::{
    Background, BoxShadow, Hsla, point, px, rgb, rgba, solid_background, transparent_black,
};

use kiki_style::{Color, rules};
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
    let scale = radius / rules::radius::CONTROL;
    let r = |base: f32| px((base * scale).round());
    Shape {
        radius: r(rules::radius::CONTROL),
        button_radius: r(rules::radius::BUTTON),
        input_radius: r(rules::radius::INPUT),
        checkbox_radius: r(rules::radius::CHECKBOX),
        menu_radius: r(rules::radius::MENU),
        menu_padding: px(4.),
        tab_radius: r(rules::radius::CONTROL),
        row_radius: r(rules::radius::ROW),
        row_inset: px(4.),
        dialog_radius: r(rules::radius::DIALOG),
        card_radius: r(rules::radius::CARD),
        panel_radius: px(0.),
        panel_gap: px(0.),
        panel_border: px(0.),
    }
}

struct Accented {
    accent: u32,
    selected: u32,
    selected_border: u32,
    soft: u32,
    soft_text: u32,
    tint: u32,
    current_cell: u32,
}

fn accented(accent: Accent) -> Accented {
    let base = match accent {
        Accent::Blue => kiki_style::LIGHT.accent,
        Accent::Green => Color(0x1e7a3c),
        Accent::Graphite => Color(0x475467),
        Accent::Teal => Color(0x0f7173),
        Accent::Violet => Color(0x6941c6),
    };
    Accented {
        accent: base.0,
        selected: base.mix(Color::WHITE, 0.86).0,
        selected_border: base.mix(Color::WHITE, 0.35).0,
        soft: base.mix(Color::WHITE, 0.82).0,
        soft_text: base.mix(Color::BLACK, 0.45).0,
        tint: base.mix(Color::WHITE, 0.93).0,
        current_cell: base.mix(Color::WHITE, 0.84).0,
    }
}

fn washed(hex: u32, opacity: u32) -> Hsla {
    alpha((hex << 8) | opacity)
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
    let floating = shadow(0x1e325026, 4., 12., false);
    Shadows {
        control: Vec::new(),
        field: Vec::new(),
        menu: vec![floating.clone()],
        panel: Vec::new(),
        dialog: vec![floating],
    }
}

pub(super) fn palette(chosen: Accent) -> Palette {
    let k = kiki_style::LIGHT;
    let chosen = accented(chosen);
    let accent = Color(chosen.accent);
    let text = color(k.ink.0);
    let on_accent = color(k.on_accent.0);
    let content = SurfaceStyle {
        background: fill(k.surface.0),
        text,
        secondary: color(k.body.0),
        border: color(k.line.0),
        hover: color(k.hover.0),
        selected: fill(chosen.selected),
        selected_text: text,
        selected_border: color(chosen.selected_border),
        field: color(k.surface.0),
        field_border: color(k.boxline.0),
        monochrome_icons: false,
    };
    let frame = SurfaceStyle {
        background: fill(k.frame.0),
        ..content
    };
    let bar = SurfaceStyle {
        background: fill(k.frame.0),
        border: color(k.line.0),
        ..content
    };
    let control = ControlStyle {
        background: fill(k.surface.0),
        hover: fill(k.hover.0),
        press: fill(k.selected.0),
        text,
        border: color(k.boxline.0),
    };
    Palette {
        canvas: content,
        content,
        frame,
        toolbar: bar,
        navigator: SurfaceStyle {
            background: fill(k.frame.0),
            secondary: color(k.mute.0),
            border: color(k.line.0),
            ..content
        },
        tab_bar: bar,
        sub_bar: SurfaceStyle {
            background: fill(k.soft.0),
            border: color(k.line.0),
            ..content
        },
        footer: bar,
        header: SurfaceStyle {
            background: fill(k.frame.0),
            border: color(k.line.0),
            ..content
        },
        status_bar: SurfaceStyle {
            text: color(k.mute.0),
            ..bar
        },
        menu: SurfaceStyle {
            background: fill(k.popup.0),
            selected: fill(chosen.accent),
            selected_text: on_accent,
            ..content
        },
        control,
        primary: ControlStyle {
            background: fill(chosen.accent),
            hover: fill(rules::accent_hover(accent).0),
            press: fill(rules::accent_press(accent).0),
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
            line: Some(color(chosen.accent)),
        },
        segment: control,
        segment_selected: ControlStyle {
            background: fill(chosen.accent),
            hover: fill(rules::accent_hover(accent).0),
            press: fill(rules::accent_press(accent).0),
            text: on_accent,
            border: transparent_black(),
        },
        neutral: tone(k.slate.0, k.soft.0, k.body.0, k.frame.0),
        accent_tone: tone(chosen.accent, chosen.soft, chosen.soft_text, chosen.tint),
        success: tone(
            k.green.0,
            k.add_soft.0,
            k.add_ink.0,
            k.green.mix(Color::WHITE, 0.93).0,
        ),
        warning: tone(
            k.warn.0,
            k.warn_soft.0,
            k.warn_ink.0,
            k.warn.mix(Color::WHITE, 0.93).0,
        ),
        danger: tone(
            k.danger.0,
            k.del_soft.0,
            k.banner_ink.0,
            k.danger.mix(Color::WHITE, 0.92).0,
        ),
        content_color: color(k.surface.0),
        stripe: color(k.code.0),
        accent: color(chosen.accent),
        on_accent,
        text_selection: washed(chosen.accent, 0x4d),
        cell_range: washed(chosen.accent, 0x2b),
        row_inserted: washed(k.green.0, 0x2e),
        row_deleted: color(k.del_soft.0),
        cell_edited: color(k.warn_soft.0),
        disabled_text: color(k.mute.mix(Color::WHITE, 0.45).0),
        disabled_border: color(k.line.0),
        grid_line: color(k.line.0),
        null_text: color(k.mute.0),
        hint: color(k.mute.0),
        deleted_text: color(k.danger.0),
        current_cell: color(chosen.current_cell),
        current_border: color(chosen.accent),
        current_statement: color(chosen.tint),
        key_icon: color(k.warn_ink.0),
        strong_border: color(k.check.0),
        split: fill(k.frame.0),
        tooltip_background: color(k.toast.0),
        tooltip_text: color(k.toast_ink.0),
        backdrop: alpha(0x00000059),
        scrollbar_thumb: washed(k.boxline.0, 0xb3),
        syntax: SyntaxColors {
            keyword: color(chosen.accent),
            string: color(k.add_ink.0),
            number: color(k.warn_ink.0),
            comment: color(k.mute.0),
            function: color(k.purple.0),
            type_name: color(0x00657a),
            parameter: color(k.danger.0),
            operator: color(k.body.0),
            identifier: text,
        },
    }
}

pub(super) fn kiki_style(chosen: Accent) -> kiki_ui::Style {
    let k = kiki_style::LIGHT;
    let chosen = accented(chosen);
    let accent = Color(chosen.accent);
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
        accent,
        accent_hover: rules::accent_hover(accent),
        on_accent: k.on_accent,
        danger: k.danger,
        del_soft: k.del_soft,
    }
}

pub(super) fn icon_colors(icon: IconName) -> Option<IconColors> {
    use IconName::*;
    let k = kiki_style::LIGHT;
    let blue = k.blue;
    let amber = k.amber.mix(Color::BLACK, 0.2);
    let green = k.green.mix(Color::BLACK, 0.15);
    let purple = k.purple;
    let orange = k.orange;
    let red = k.red;
    let wash = |c: Color| c.mix(Color::WHITE, 0.85);
    let (stroke, filled) = match icon {
        Database | Server => (blue, wash(blue)),
        Folder | FolderOpen => (amber, amber.mix(Color::WHITE, 0.8)),
        Table | Columns => (green, wash(green)),
        View => (purple, wash(purple)),
        File | FileText | Terminal | Function => (blue, wash(blue)),
        Save => (blue, wash(blue)),
        Lock => (amber, amber.mix(Color::WHITE, 0.8)),
        Play | PlayScript | Plug | Plus | Commit => (green, wash(green)),
        Filter => (blue, wash(blue)),
        Unplug | Remove | Trash => (red, k.del_soft),
        Rollback => (orange, wash(orange)),
        Refresh | ChevronsLeft | ChevronsRight | Download | Upload | Copy | SortAscending
        | SortDescending => (blue, wash(blue)),
        Key => (amber, amber.mix(Color::WHITE, 0.8)),
        _ => return None,
    };
    Some(IconColors {
        stroke: color(stroke.0),
        fill: Some(color(filled.0)),
    })
}
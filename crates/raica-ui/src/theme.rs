mod dark;
mod light;
pub mod size;
mod style;

use gpui::{App, Global, Hsla, SharedString};
use raica_domain::{Accent, GridFont, Settings};

use crate::{
    fonts::{CODE_FONT, ui_font},
    icon::IconName,
};

pub use style::{
    ControlKind, ControlStyle, IconColors, Palette, Shadows, Shape, Surface, SurfaceStyle,
    SyntaxColors, TabStyle, Tone, ToneColors,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    Light,
    Dark,
}

impl Appearance {
    pub fn toggled(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

#[derive(Clone)]
pub struct Theme {
    pub appearance: Appearance,
    pub palette: Palette,
    pub shape: Shape,
    pub shadows: Shadows,
    pub font: SharedString,
    pub code_font: SharedString,
    pub(crate) settings: Settings,
}

impl Global for Theme {}

impl Theme {
    pub fn of(cx: &App) -> &Theme {
        cx.global::<Theme>()
    }

    pub fn surface(&self, surface: Surface) -> SurfaceStyle {
        self.palette.surface(surface)
    }

    pub fn tone(&self, tone: Tone) -> ToneColors {
        self.palette.tone(tone)
    }

    pub fn ink(&self, tone: Tone) -> Hsla {
        match tone {
            Tone::Warning => self.palette.key_icon,
            _ => self.tone(tone).solid,
        }
    }

    pub fn icon_colors(&self, icon: IconName) -> Option<IconColors> {
        match self.appearance {
            Appearance::Light => light::icon_colors(icon),
            Appearance::Dark => dark::icon_colors(icon),
        }
    }

    pub fn tone_icon(&self, tone: Tone) -> IconColors {
        IconColors {
            stroke: self.ink(tone),
            fill: Some(self.tone(tone).soft),
        }
    }

    pub fn grid_font(&self) -> SharedString {
        match self.settings.grid.font {
            GridFont::Interface => self.font.clone(),
            GridFont::Code => self.code_font.clone(),
        }
    }

    fn preset(appearance: Appearance, settings: Settings, cx: &App) -> Self {
        let accent = settings.interface.accent;
        let palette = match appearance {
            Appearance::Light => light::palette(accent),
            Appearance::Dark => dark::palette(accent),
        };
        let chosen = |family: &Option<String>, bundled: &'static str| match family {
            Some(family) => SharedString::from(family.clone()),
            None => SharedString::new_static(bundled),
        };
        Self {
            appearance,
            palette,
            shape: light::shape(f32::from(settings.interface.radius)),
            shadows: light::shadows(),
            font: chosen(&settings.interface.font, ui_font(cx)),
            code_font: chosen(&settings.editor.font, CODE_FONT),
            settings,
        }
    }

    pub(crate) fn install(appearance: Appearance, cx: &mut App) {
        let theme = Theme::preset(appearance, Settings::default(), cx);
        cx.set_global(theme);
        sync_behaviour_theme(cx);
        sync_kiki_style(cx);
    }
}

pub fn settings(cx: &App) -> &Settings {
    &Theme::of(cx).settings
}

pub fn accent_color(accent: Accent, cx: &App) -> Hsla {
    match Theme::of(cx).appearance {
        Appearance::Light => light::palette(accent).accent,
        Appearance::Dark => dark::palette(accent).accent,
    }
}

pub fn apply(appearance: Appearance, settings: Settings, cx: &mut App) {
    let theme = Theme::preset(appearance, settings, cx);
    cx.set_global(theme);
    sync_behaviour_theme(cx);
    sync_kiki_style(cx);
    cx.refresh_windows();
}

fn sync_behaviour_theme(cx: &mut App) {
    let theme = Theme::of(cx).clone();
    let content = theme.surface(Surface::Content);
    let base = gpui_base::Theme::global_mut(cx);
    base.appearance = match theme.appearance {
        Appearance::Light => gpui_base::ThemeAppearance::Light,
        Appearance::Dark => gpui_base::ThemeAppearance::Dark,
    };
    let colors = &mut base.tokens.colors;
    colors.background = theme.palette.content_color;
    colors.foreground = content.text;
    colors.surface = theme.palette.content_color;
    colors.surface_foreground = content.text;
    colors.primary = theme.palette.accent;
    colors.primary_foreground = theme.palette.on_accent;
    colors.muted = content.hover;
    colors.muted_foreground = content.secondary;
    colors.accent = content.hover;
    colors.accent_foreground = content.text;
    colors.destructive = theme.tone(Tone::Danger).solid;
    colors.border = content.border;
    colors.input = content.field_border;
    colors.ring = theme.palette.accent;
    colors.selection = theme.palette.text_selection;
    base.tokens.typography.sans = theme.font;
    base.tokens.typography.mono = theme.code_font;
}

fn sync_kiki_style(cx: &App) {
    let theme = Theme::of(cx);
    let style = match theme.appearance {
        Appearance::Light => light::kiki_style(theme.settings.interface.accent),
        Appearance::Dark => dark::kiki_style(theme.settings.interface.accent),
    };
    kiki_ui::set_style(style);
}

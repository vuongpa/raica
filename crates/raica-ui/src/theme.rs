mod dark;
mod light;
pub mod size;
mod style;

use gpui::{App, Global, Hsla, SharedString};

use crate::{
    fonts::{CODE_FONT, UI_FONT},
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

    fn preset(appearance: Appearance, font: SharedString, code_font: SharedString) -> Self {
        let palette = match appearance {
            Appearance::Light => light::palette(),
            Appearance::Dark => dark::palette(),
        };
        Self {
            appearance,
            palette,
            shape: light::shape(),
            shadows: light::shadows(),
            font,
            code_font,
        }
    }

    pub(crate) fn install(appearance: Appearance, cx: &mut App) {
        let font = SharedString::new_static(UI_FONT);
        let code_font = SharedString::new_static(CODE_FONT);
        cx.set_global(Theme::preset(appearance, font, code_font));
        sync_behaviour_theme(cx);
    }

    pub fn update(cx: &mut App, change: impl FnOnce(&mut Theme)) {
        change(cx.global_mut::<Theme>());
        sync_behaviour_theme(cx);
        cx.refresh_windows();
    }
}

pub fn set_appearance(appearance: Appearance, cx: &mut App) {
    Theme::update(cx, |theme| {
        *theme = Theme::preset(appearance, theme.font.clone(), theme.code_font.clone());
    });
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

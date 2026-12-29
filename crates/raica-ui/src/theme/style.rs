use gpui::{Background, BoxShadow, Hsla, Pixels};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Surface {
    Canvas,
    #[default]
    Content,
    Frame,
    Toolbar,
    Navigator,
    TabBar,
    SubBar,
    Footer,
    Header,
    StatusBar,
    Menu,
}

impl Surface {
    pub fn is_chrome(self) -> bool {
        matches!(
            self,
            Surface::Toolbar
                | Surface::SubBar
                | Surface::Footer
                | Surface::StatusBar
                | Surface::Header
                | Surface::TabBar
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlKind {
    #[default]
    Default,
    Primary,
    Danger,
}

#[derive(Clone, Copy)]
pub struct SurfaceStyle {
    pub background: Background,
    pub text: Hsla,
    pub secondary: Hsla,
    pub border: Hsla,
    pub hover: Hsla,
    pub selected: Background,
    pub selected_text: Hsla,
    pub selected_border: Hsla,
    pub field: Hsla,
    pub field_border: Hsla,
    pub monochrome_icons: bool,
}

#[derive(Clone, Copy)]
pub struct ControlStyle {
    pub background: Background,
    pub hover: Background,
    pub press: Background,
    pub text: Hsla,
    pub border: Hsla,
}

#[derive(Clone, Copy)]
pub struct TabStyle {
    pub text: Hsla,
    pub line: Option<Hsla>,
}

#[derive(Clone, Copy)]
pub struct ToneColors {
    pub solid: Hsla,
    pub soft: Hsla,
    pub soft_text: Hsla,
    pub tint: Hsla,
}

#[derive(Clone, Copy)]
pub struct IconColors {
    pub stroke: Hsla,
    pub fill: Option<Hsla>,
}

#[derive(Clone, Copy)]
pub struct SyntaxColors {
    pub keyword: Hsla,
    pub string: Hsla,
    pub number: Hsla,
    pub comment: Hsla,
    pub function: Hsla,
    pub type_name: Hsla,
    pub parameter: Hsla,
    pub operator: Hsla,
    pub identifier: Hsla,
}

#[derive(Clone, Copy)]
pub struct Shape {
    pub radius: Pixels,
    pub button_radius: Pixels,
    pub input_radius: Pixels,
    pub checkbox_radius: Pixels,
    pub menu_radius: Pixels,
    pub menu_padding: Pixels,
    pub row_radius: Pixels,
    pub row_inset: Pixels,
    pub dialog_radius: Pixels,
    pub panel_radius: Pixels,
    pub panel_gap: Pixels,
    pub panel_border: Pixels,
}

#[derive(Clone, Default)]
pub struct Shadows {
    pub menu: Vec<BoxShadow>,
    pub panel: Vec<BoxShadow>,
    pub dialog: Vec<BoxShadow>,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub canvas: SurfaceStyle,
    pub content: SurfaceStyle,
    pub frame: SurfaceStyle,
    pub toolbar: SurfaceStyle,
    pub navigator: SurfaceStyle,
    pub tab_bar: SurfaceStyle,
    pub sub_bar: SurfaceStyle,
    pub footer: SurfaceStyle,
    pub header: SurfaceStyle,
    pub status_bar: SurfaceStyle,
    pub menu: SurfaceStyle,
    pub control: ControlStyle,
    pub primary: ControlStyle,
    pub danger_control: ControlStyle,
    pub tab: TabStyle,
    pub tab_active: TabStyle,
    pub segment: ControlStyle,
    pub segment_selected: ControlStyle,
    pub neutral: ToneColors,
    pub accent_tone: ToneColors,
    pub success: ToneColors,
    pub warning: ToneColors,
    pub danger: ToneColors,
    pub content_color: Hsla,
    pub stripe: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub text_selection: Hsla,
    pub cell_range: Hsla,
    pub row_inserted: Hsla,
    pub row_deleted: Hsla,
    pub cell_edited: Hsla,
    pub disabled_text: Hsla,
    pub grid_line: Hsla,
    pub null_text: Hsla,
    pub hint: Hsla,
    pub deleted_text: Hsla,
    pub current_cell: Hsla,
    pub current_border: Hsla,
    pub current_statement: Hsla,
    pub key_icon: Hsla,
    pub strong_border: Hsla,
    pub split: Background,
    pub tooltip_background: Hsla,
    pub tooltip_text: Hsla,
    pub backdrop: Hsla,
    pub scrollbar_thumb: Hsla,
    pub syntax: SyntaxColors,
}

impl Palette {
    pub fn surface(&self, surface: Surface) -> SurfaceStyle {
        match surface {
            Surface::Canvas => self.canvas,
            Surface::Content => self.content,
            Surface::Frame => self.frame,
            Surface::Toolbar => self.toolbar,
            Surface::Navigator => self.navigator,
            Surface::TabBar => self.tab_bar,
            Surface::SubBar => self.sub_bar,
            Surface::Footer => self.footer,
            Surface::Header => self.header,
            Surface::StatusBar => self.status_bar,
            Surface::Menu => self.menu,
        }
    }

    pub fn tone(&self, tone: Tone) -> ToneColors {
        match tone {
            Tone::Neutral => self.neutral,
            Tone::Accent => self.accent_tone,
            Tone::Success => self.success,
            Tone::Warning => self.warning,
            Tone::Danger => self.danger,
        }
    }

    pub fn control(&self, kind: ControlKind) -> ControlStyle {
        match kind {
            ControlKind::Default => self.control,
            ControlKind::Primary => self.primary,
            ControlKind::Danger => self.danger_control,
        }
    }
}

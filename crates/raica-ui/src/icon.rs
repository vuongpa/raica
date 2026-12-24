use gpui::{App, Hsla, IntoElement, ParentElement, Pixels, RenderOnce, Styled, Window, div, svg};

use crate::theme::{Theme, Tone, size};

macro_rules! filled {
    ($($variant:ident => $file:literal),+ $(,)?) => {
        [$((
            IconName::$variant,
            concat!("raica-ui/icons/fill/", $file, ".svg"),
            include_bytes!(concat!("../assets/icons/fill/", $file, ".svg")) as &[u8],
        )),+]
    };
}

macro_rules! icons {
    ($($variant:ident => $file:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum IconName {
            $($variant),+
        }

        impl IconName {
            pub const ALL: &'static [IconName] = &[$(IconName::$variant),+];

            pub fn path(self) -> &'static str {
                match self {
                    $(IconName::$variant => concat!("raica-ui/icons/", $file, ".svg")),+
                }
            }

            pub(crate) fn bytes(self) -> &'static [u8] {
                match self {
                    $(IconName::$variant => {
                        include_bytes!(concat!("../assets/icons/", $file, ".svg"))
                    }),+
                }
            }
        }
    };
}

icons! {
    Plus => "plus",
    Close => "x",
    Check => "check",
    Minimize => "minus",
    Remove => "minus",
    Maximize => "square",
    Restore => "copy",
    Copy => "copy",
    Search => "search",
    ChevronDown => "chevron-down",
    ChevronRight => "chevron-right",
    ChevronUp => "chevron-up",
    ChevronLeft => "chevron-left",
    ChevronsLeft => "chevrons-left",
    ChevronsRight => "chevrons-right",
    ArrowUp => "arrow-up",
    ArrowDown => "arrow-down",
    SortAscending => "arrow-up-narrow-wide",
    SortDescending => "arrow-down-wide-narrow",
    Swap => "arrow-left-right",
    File => "file",
    FileText => "file-text",
    Folder => "folder",
    FolderOpen => "folder-open",
    Database => "database",
    Table => "table-2",
    View => "view",
    Columns => "columns-3",
    Key => "key-round",
    Link => "link",
    Hash => "hash",
    List => "list",
    Tree => "list-tree",
    Sigma => "sigma",
    Function => "square-function",
    Terminal => "square-terminal",
    Play => "play",
    PlayScript => "square-play",
    Plug => "plug",
    Unplug => "unplug",
    Lock => "lock",
    Unlock => "lock-open",
    Commit => "circle-check",
    Rollback => "undo-2",
    Refresh => "refresh-cw",
    Save => "save",
    Trash => "trash",
    Edit => "pencil",
    Download => "download",
    Upload => "upload",
    History => "clock",
    Settings => "settings",
    Filter => "funnel",
    Eye => "eye",
    EyeOff => "eye-off",
    Pin => "pin",
    Unpin => "pin-off",
    Info => "info",
    Warning => "triangle-alert",
    Error => "circle-x",
    Spinner => "loader-circle",
    Sun => "sun",
    Moon => "moon",
    BookOpen => "book-open",
    Dashboard => "layout-dashboard",
    More => "ellipsis",
    Dot => "circle-dot",
    Braces => "braces",
    Zap => "zap",
    Cut => "scissors",
    Paste => "clipboard-paste",
    Language => "languages",
    Server => "server",
}

const FILLED: &[(IconName, &str, &[u8])] = &filled![
    Database => "database",
    Folder => "folder",
    FolderOpen => "folder-open",
    Table => "table-2",
    View => "view",
    File => "file",
    FileText => "file-text",
    Save => "save",
    Lock => "lock",
    Play => "play",
    PlayScript => "square-play",
    Filter => "funnel",
    Terminal => "square-terminal",
    Function => "square-function",
    Key => "key-round",
];

impl IconName {
    pub fn fill_path(self) -> Option<&'static str> {
        FILLED
            .iter()
            .find(|(icon, _, _)| *icon == self)
            .map(|(_, path, _)| *path)
    }

    pub(crate) fn fill_assets() -> &'static [(IconName, &'static str, &'static [u8])] {
        FILLED
    }
}

#[derive(Clone, Copy)]
enum Paint {
    Themed,
    Plain(Hsla),
    Toned(Tone),
}

#[derive(Clone, Copy)]
enum Extent {
    Normal,
    Small,
    Exact(Pixels),
}

#[derive(IntoElement)]
pub struct Icon {
    name: IconName,
    size: Extent,
    paint: Paint,
}

impl Icon {
    pub fn new(name: IconName) -> Self {
        Self {
            name,
            size: Extent::Normal,
            paint: Paint::Themed,
        }
    }

    pub fn small(mut self) -> Self {
        self.size = Extent::Small;
        self
    }

    pub fn sized(mut self, size: Pixels) -> Self {
        self.size = Extent::Exact(size);
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.paint = Paint::Plain(color);
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.paint = Paint::Toned(tone);
        self
    }
}

impl From<IconName> for Icon {
    fn from(name: IconName) -> Self {
        Icon::new(name)
    }
}

impl RenderOnce for Icon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(cx);
        let inherited = window.text_style().color;
        let (stroke, filled) = match self.paint {
            Paint::Plain(color) => (color, None),
            Paint::Toned(tone) => {
                let colors = theme.tone_icon(tone);
                (colors.stroke, colors.fill)
            }
            Paint::Themed => theme
                .icon_colors(self.name)
                .map_or((inherited, None), |colors| (colors.stroke, colors.fill)),
        };
        let extent = match self.size {
            Extent::Normal => size::icon(cx),
            Extent::Small => size::small_icon(cx),
            Extent::Exact(extent) => extent,
        };
        let layer = |path: &'static str, color: Hsla| {
            svg()
                .absolute()
                .top_0()
                .left_0()
                .path(path)
                .size(extent)
                .text_color(color)
        };
        div()
            .relative()
            .flex_none()
            .size(extent)
            .children(
                self.name
                    .fill_path()
                    .zip(filled)
                    .map(|(path, color)| layer(path, color)),
            )
            .child(layer(self.name.path(), stroke))
    }
}

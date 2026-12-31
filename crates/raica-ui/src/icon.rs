use gpui::{App, Hsla, IntoElement, Pixels, RenderOnce, Styled, Window, svg};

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
    Search => "magnifying-glass",
    ChevronDown => "caret-down",
    ChevronRight => "caret-right",
    ChevronUp => "caret-up",
    ChevronLeft => "caret-left",
    ChevronsLeft => "caret-double-left",
    ChevronsRight => "caret-double-right",
    ArrowUp => "arrow-up",
    ArrowDown => "arrow-down",
    SortAscending => "sort-ascending",
    SortDescending => "sort-descending",
    Swap => "arrows-left-right",
    File => "file",
    FileText => "file-text",
    Folder => "folder",
    FolderOpen => "folder-open",
    Database => "database",
    Table => "table",
    View => "eyeglasses",
    Columns => "columns",
    Key => "key",
    Link => "link",
    Hash => "hash",
    List => "list",
    Tree => "tree-view",
    Sigma => "sigma",
    Function => "function",
    Terminal => "terminal-window",
    Play => "play",
    PlayScript => "play-circle",
    Plug => "plug",
    Unplug => "plugs",
    Lock => "lock",
    Unlock => "lock-open",
    Commit => "check-circle",
    Rollback => "arrow-u-up-left",
    Refresh => "arrows-clockwise",
    Save => "floppy-disk",
    Trash => "trash",
    Edit => "pencil-simple",
    Download => "download-simple",
    Upload => "upload-simple",
    History => "clock",
    Settings => "gear",
    Filter => "funnel",
    Eye => "eye",
    EyeOff => "eye-slash",
    Pin => "push-pin",
    Unpin => "push-pin-slash",
    Info => "info",
    Warning => "warning",
    Error => "x-circle",
    Spinner => "circle-notch",
    Sun => "sun",
    Moon => "moon",
    BookOpen => "book-open",
    Dashboard => "layout",
    More => "dots-three",
    Dot => "radio-button",
    Braces => "brackets-curly",
    Zap => "lightning",
    Cut => "scissors",
    Paste => "clipboard-text",
    Language => "translate",
    Server => "hard-drives",
}

const FILLED: &[(IconName, &str, &[u8])] = &filled![
    Database => "database",
    Columns => "columns",
    Link => "link",
    Hash => "hash",
    Braces => "brackets-curly",
    Folder => "folder",
    FolderOpen => "folder-open",
    Table => "table",
    View => "eyeglasses",
    File => "file",
    FileText => "file-text",
    Save => "floppy-disk",
    Lock => "lock",
    Play => "play",
    PlayScript => "play-circle",
    Filter => "funnel",
    Terminal => "terminal-window",
    Function => "function",
    Key => "key",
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
    active: bool,
}

impl Icon {
    pub fn new(name: IconName) -> Self {
        Self {
            name,
            size: Extent::Normal,
            paint: Paint::Themed,
            active: false,
        }
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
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
        let color = match self.paint {
            Paint::Plain(color) => color,
            Paint::Toned(tone) => theme.ink(tone),
            Paint::Themed => theme.icon_color(self.name).unwrap_or(inherited),
        };
        let extent = match self.size {
            Extent::Normal => size::icon(cx),
            Extent::Small => size::small_icon(cx),
            Extent::Exact(extent) => extent,
        };
        let path = self
            .name
            .fill_path()
            .filter(|_| self.active)
            .unwrap_or_else(|| self.name.path());
        svg().flex_none().path(path).size(extent).text_color(color)
    }
}

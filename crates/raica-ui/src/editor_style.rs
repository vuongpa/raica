use std::sync::Arc;

use gpui_base::input::InputEditorStyle;

use crate::{
    highlight::SyntaxStyles,
    theme::{Surface, Theme},
};

pub(crate) fn editor_style(theme: &Theme, surface: Surface) -> InputEditorStyle {
    let surface = theme.surface(surface);
    InputEditorStyle {
        foreground: surface.text,
        muted_foreground: theme.palette.hint,
        background: theme.palette.content_color,
        border: surface.border,
        selection: theme.palette.text_selection,
        caret: surface.text,
        highlight_styles: Arc::new(SyntaxStyles(theme.palette.syntax)),
        ..Default::default()
    }
}

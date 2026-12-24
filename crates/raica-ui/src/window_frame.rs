use gpui::{
    AnyElement, App, Context, CursorStyle, Decorations, Div, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, ResizeEdge, Stateful, Styled, Tiling, Window, div,
    prelude::FluentBuilder as _,
};
use gpui_base::{Root, RootPlugin};

use crate::theme::{Surface, Theme, size};

pub(crate) struct WindowFrame;

impl WindowFrame {
    pub(crate) fn new(_: &mut Window, _: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for WindowFrame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

impl RootPlugin for WindowFrame {
    fn style(&self, surface: &mut Stateful<Div>, _: &mut Window, cx: &mut App) {
        let theme = Theme::of(cx);
        let canvas = theme.surface(Surface::Canvas);
        let style = surface.style();
        style.background = Some(canvas.background.into());
        style.text.color = Some(canvas.text);
        style.text.font_family = Some(theme.font.clone());
        style.text.font_size = Some(size::font(cx).into());
        style.text.line_height = Some(size::line(cx).into());
    }

    fn decorate(
        &self,
        surface: AnyElement,
        _: &Root,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let tiling = match window.window_decorations() {
            Decorations::Client { tiling } if !window.is_maximized() && !window.is_fullscreen() => {
                tiling
            }
            _ => return surface,
        };
        let border = Theme::of(cx).palette.strong_border;
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .size_full()
                    .when(!tiling.top, |this| this.border_t_1())
                    .when(!tiling.bottom, |this| this.border_b_1())
                    .when(!tiling.left, |this| this.border_l_1())
                    .when(!tiling.right, |this| this.border_r_1())
                    .border_color(border)
                    .child(surface),
            )
            .children(resize_handles(tiling))
            .into_any_element()
    }
}

fn handle(edge: ResizeEdge, cursor: CursorStyle) -> Div {
    div().absolute().occlude().cursor(cursor).on_mouse_down(
        MouseButton::Left,
        move |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(edge);
        },
    )
}

fn resize_handles(tiling: Tiling) -> Vec<Div> {
    let edge = size::RESIZE_EDGE;
    let corner = size::RESIZE_CORNER;
    let sides = [
        (
            !tiling.top,
            handle(ResizeEdge::Top, CursorStyle::ResizeUpDown)
                .top_0()
                .left(corner)
                .right(corner)
                .h(edge),
        ),
        (
            !tiling.bottom,
            handle(ResizeEdge::Bottom, CursorStyle::ResizeUpDown)
                .bottom_0()
                .left(corner)
                .right(corner)
                .h(edge),
        ),
        (
            !tiling.left,
            handle(ResizeEdge::Left, CursorStyle::ResizeLeftRight)
                .left_0()
                .top(corner)
                .bottom(corner)
                .w(edge),
        ),
        (
            !tiling.right,
            handle(ResizeEdge::Right, CursorStyle::ResizeLeftRight)
                .right_0()
                .top(corner)
                .bottom(corner)
                .w(edge),
        ),
        (
            !tiling.top && !tiling.left,
            handle(ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight)
                .top_0()
                .left_0()
                .size(corner),
        ),
        (
            !tiling.top && !tiling.right,
            handle(ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft)
                .top_0()
                .right_0()
                .size(corner),
        ),
        (
            !tiling.bottom && !tiling.left,
            handle(ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft)
                .bottom_0()
                .left_0()
                .size(corner),
        ),
        (
            !tiling.bottom && !tiling.right,
            handle(ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight)
                .bottom_0()
                .right_0()
                .size(corner),
        ),
    ];
    sides
        .into_iter()
        .filter_map(|(free, handle)| free.then_some(handle))
        .collect()
}

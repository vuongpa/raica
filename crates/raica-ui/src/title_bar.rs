use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, App, Decorations, Div, InteractiveElement, IntoElement, MouseButton, ParentElement,
    RenderOnce, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
    solid_background,
};

use crate::{
    icon::IconName,
    icon_button::icon_button,
    labels::Labels,
    theme::{Surface, Theme, Tone, size},
    window_ext::WindowExt as _,
};

#[derive(Default, IntoElement)]
pub struct TitleBar {
    tone: Option<Tone>,
    children: Vec<AnyElement>,
    end: Vec<AnyElement>,
    always_controls: bool,
}

impl TitleBar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tone(mut self, tone: Option<Tone>) -> Self {
        self.tone = tone;
        self
    }

    pub fn end(mut self, element: impl IntoElement) -> Self {
        self.end.push(element.into_any_element());
        self
    }

    pub fn always_show_controls(mut self, always: bool) -> Self {
        self.always_controls = always;
        self
    }
}

impl ParentElement for TitleBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

fn group(children: Vec<AnyElement>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(size::BAR_GAP)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .children(children)
}

#[cfg(target_os = "macos")]
fn place_traffic_lights(window: &mut Window, cx: &mut App) {
    let wanted = size::traffic_lights(cx);
    let placed = window.use_keyed_state("traffic-lights", cx, |_, _| None);
    if *placed.read(cx) != Some(wanted) {
        window.set_traffic_light_position(wanted);
        placed.update(cx, |placed, _| *placed = Some(wanted));
    }
}

fn window_controls(window: &Window, cx: &App) -> impl IntoElement {
    let labels = Labels::of(cx);
    let (zoom_icon, zoom_label) = if window.is_maximized() {
        (IconName::Restore, labels.restore.clone())
    } else {
        (IconName::Maximize, labels.maximize.clone())
    };
    let button = |id: &'static str, icon| {
        icon_button(id, icon)
            .surface(Surface::Toolbar)
            .monochrome()
            .width(size::window_button(cx))
    };
    group(vec![
        button("window-minimize", IconName::Minimize)
            .tooltip(labels.minimize.clone())
            .on_click(|_, window, _| window.minimize_window())
            .into_any_element(),
        button("window-zoom", zoom_icon)
            .tooltip(zoom_label)
            .on_click(|_, window, _| window.zoom_window())
            .into_any_element(),
        button("window-close", IconName::Close)
            .tooltip(labels.close.clone())
            .on_click(|_, window, cx| window.request_window_close(cx))
            .into_any_element(),
    ])
    .flex_none()
}

impl RenderOnce for TitleBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        place_traffic_lights(window, cx);
        let theme = Theme::of(cx);
        let bar = theme.surface(Surface::Toolbar);
        let background = self.tone.map_or(bar.background, |tone| {
            solid_background(theme.tone(tone).tint)
        });
        let border = self
            .tone
            .map_or(bar.field_border, |tone| theme.tone(tone).solid);
        let mac = cfg!(target_os = "macos");
        let client = matches!(window.window_decorations(), Decorations::Client { .. });
        let controls = !mac && (self.always_controls || client);
        let dragging = window
            .use_keyed_state("title-bar-drag", cx, |_, _| Rc::new(Cell::new(false)))
            .read(cx)
            .clone();
        let pressed = dragging.clone();
        let released = dragging.clone();

        div()
            .id("title-bar")
            .flex()
            .flex_none()
            .items_center()
            .gap(size::BAR_GAP)
            .h(size::title_bar(cx))
            .w_full()
            .px(size::FIELD_PADDING)
            .when(mac && !window.is_fullscreen(), |this| {
                this.pl(size::TRAFFIC_LIGHTS)
            })
            .bg(background)
            .border_b_1()
            .border_color(border)
            .text_color(bar.text)
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                if !window.default_prevented() {
                    pressed.set(true);
                }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, _| released.set(false))
            .on_mouse_move(move |_, window, _| {
                if dragging.replace(false) {
                    window.start_window_move();
                }
            })
            .on_mouse_down(MouseButton::Right, |event, window, _| {
                window.show_window_menu(event.position);
            })
            .on_click(|event, window, _| {
                if event.click_count() == 2 {
                    window.zoom_window();
                }
            })
            .child(group(self.children).min_w_0())
            .child(div().flex_1().min_w_0())
            .child(group(self.end).flex_none())
            .when(controls, |this| this.child(window_controls(window, cx)))
    }
}

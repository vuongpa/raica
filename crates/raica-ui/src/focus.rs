use gpui::{
    App, BoxShadow, InteractiveElement, KeyBinding, KeyDownEvent, MouseButton, NoAction,
    Styled as _, Window, point, px,
};
use kiki_style::rules;

use crate::theme::Theme;

const CONTEXT: &str = "RaicaControl";

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("enter", NoAction {}, Some(CONTEXT))]);
}

fn claim_enter(event: &KeyDownEvent, window: &mut Window, _: &mut App) {
    if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
        window.prevent_default();
    }
}

pub(crate) fn ringed<E: InteractiveElement>(element: E, inset: bool, cx: &App) -> E {
    let ring = vec![BoxShadow {
        color: Theme::of(cx).palette.accent,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(rules::FOCUS_BORDER),
        inset,
    }];
    element
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .focus_visible(move |style| style.shadow(ring))
}

pub(crate) fn pressed_by_enter<E: InteractiveElement>(element: E) -> E {
    element.key_context(CONTEXT).on_key_down(claim_enter)
}

pub(crate) fn tab_stop<E: InteractiveElement>(element: E, inset: bool, cx: &App) -> E {
    pressed_by_enter(ringed(element.tab_index(0), inset, cx))
}

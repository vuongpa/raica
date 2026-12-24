use std::rc::Rc;

use gpui::{
    App, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce, Styled, Window,
    div, prelude::FluentBuilder as _,
};

use crate::{
    completion::Completion,
    icon::Icon,
    theme::{Surface, Theme, size},
};

type Pick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(crate) struct CompletionPopup {
    items: Rc<Vec<Completion>>,
    selected: usize,
    on_pick: Pick,
}

impl CompletionPopup {
    pub(crate) fn new(
        items: Rc<Vec<Completion>>,
        selected: usize,
        on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            items,
            selected,
            on_pick: Rc::new(on_pick),
        }
    }
}

impl RenderOnce for CompletionPopup {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(cx);
        let menu = theme.surface(Surface::Menu);
        let first = (self.selected + 1).saturating_sub(size::COMPLETION_ROWS);
        let rows =
            self.items
                .iter()
                .enumerate()
                .skip(first)
                .take(size::COMPLETION_ROWS)
                .map(|(index, item)| {
                    let selected = index == self.selected;
                    let pick = self.on_pick.clone();
                    div()
                        .id(("completion", index))
                        .flex()
                        .items_center()
                        .gap(size::ICON_GAP)
                        .h(size::menu_item(cx))
                        .mx(theme.shape.row_inset)
                        .px(size::PADDING)
                        .rounded(theme.shape.row_radius)
                        .map(|this| {
                            if selected {
                                this.bg(menu.selected).text_color(menu.selected_text)
                            } else {
                                this.hover(|style| style.bg(menu.hover))
                            }
                        })
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            pick(index, window, cx);
                        })
                        .child(div().flex_none().w(size::icon(cx)).children(item.icon.map(
                            |icon| {
                                let icon = Icon::new(icon);
                                if selected {
                                    icon.color(menu.selected_text)
                                } else {
                                    icon
                                }
                            },
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(item.label.clone()),
                        )
                        .when_some(item.detail.clone(), |this, detail| {
                            this.child(
                                div()
                                    .flex_none()
                                    .text_size(size::small_font(cx))
                                    .when(!selected, |this| this.text_color(theme.palette.hint))
                                    .child(detail),
                            )
                        })
                });
        div()
            .occlude()
            .flex()
            .flex_col()
            .w(size::completion_width(cx))
            .py(theme.shape.menu_padding)
            .bg(menu.background)
            .border_1()
            .border_color(menu.field_border)
            .rounded(theme.shape.menu_radius)
            .shadow(theme.shadows.menu.clone())
            .font_family(theme.font.clone())
            .text_size(size::font(cx))
            .line_height(size::line(cx))
            .text_color(menu.text)
            .children(rows)
    }
}

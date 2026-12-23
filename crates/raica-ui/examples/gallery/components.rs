use gpui::{App, IntoElement, ParentElement, Styled, Window, div};
use raica_ui::{
    Badge, Button, Checkbox, IconName, ScrollArea, Segmented, Select, Spinner, Toast,
    WindowExt as _,
    theme::{Theme, Tone, size},
};

fn line() -> gpui::Div {
    div().flex().items_center().gap(size::GAP)
}

pub fn showcase(cx: &App) -> impl IntoElement {
    let content = Theme::of(cx).palette.content_color;
    let icons = IconName::ALL
        .iter()
        .map(|icon| raica_ui::Icon::new(*icon).into_any_element());
    ScrollArea::new("components").child(
        div()
            .flex()
            .flex_col()
            .gap(size::PANEL_PADDING)
            .p(size::PANEL_PADDING)
            .bg(content)
            .child(
                line()
                    .child(Button::new("plain").label("Button"))
                    .child(Button::new("primary").primary().label("Primary"))
                    .child(Button::new("danger").danger().label("Delete"))
                    .child(Button::new("ghost").ghost().label("Ghost"))
                    .child(Button::new("off").label("Disabled").disabled(true))
                    .child(Button::new("busy").label("Running").loading(true))
                    .child(
                        Button::new("menu")
                            .label("Menu")
                            .caret()
                            .menu(|menu, _, _| menu.entry("First", |_, _| {}).note("A note")),
                    )
                    .child(
                        Button::new("tip")
                            .ghost()
                            .square()
                            .icon(IconName::Refresh)
                            .tooltip("Refresh  F5"),
                    ),
            )
            .child(
                line()
                    .child(Badge::new("neutral"))
                    .child(Badge::new("accent").tone(Tone::Accent))
                    .child(Badge::new("ok").tone(Tone::Success))
                    .child(Badge::new("STG").tone(Tone::Warning).solid())
                    .child(Badge::new("PROD").tone(Tone::Danger).solid())
                    .child(Badge::new("DEV").outline())
                    .child(Spinner::new()),
            )
            .child(
                line()
                    .child(Checkbox::new("on").label("Checked").checked(true))
                    .child(Checkbox::new("unchecked").label("Unchecked"))
                    .child(
                        Segmented::new("demo")
                            .item("Grid")
                            .item("Record")
                            .item("Text"),
                    )
                    .child(
                        Select::new("empty")
                            .placeholder("Choose")
                            .options(["A", "B"]),
                    ),
            )
            .child(
                line()
                    .child(Button::new("toast-ok").label("Success toast").on_click(
                        |_, window: &mut Window, cx| {
                            window.toast(Toast::success("3 rows saved"), cx);
                        },
                    ))
                    .child(Button::new("toast-error").label("Error toast").on_click(
                        |_, window, cx| {
                            window.toast(Toast::error("relation \"userz\" does not exist"), cx);
                        },
                    ))
                    .child(Button::new("sheet").label("History sheet").on_click(
                        |_, window, cx| {
                            window.open_sheet(cx, |sheet, _, _| {
                                sheet.title("Query history").child(
                                    ScrollArea::new("history").children((1..40).map(|n| {
                                        div()
                                            .px(size::TAB_PADDING)
                                            .py(size::TIGHT_GAP)
                                            .child(format!("select * from orders limit {n};"))
                                    })),
                                )
                            });
                        },
                    )),
            )
            .child(div().flex().flex_wrap().gap(size::GAP).children(icons)),
    )
}

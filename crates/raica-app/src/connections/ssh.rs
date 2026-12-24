use gpui::{
    App, ClipboardItem, Entity, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use raica_domain::{Error, Refusal};
use raica_ui::{
    Button, Dialog, WindowExt as _,
    theme::{Theme, size},
};

use crate::{
    connections::{ConnectionHub, LinkState, SessionKey, Target},
    dialogs,
    i18n::tr,
};

pub fn run_once_command(error: &Error) -> Option<String> {
    match error {
        Error::Refused(Refusal::SshTunnel { command, .. }) => command.clone(),
        _ => None,
    }
}

pub fn copy_command_button(command: String, cx: &App) -> Button {
    Button::new("copy-ssh-command")
        .label(tr(cx).copy_command())
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(command.clone())))
}

pub fn open_tunnel_failure(
    hub: &Entity<ConnectionHub>,
    key: &SessionKey,
    window: &mut Window,
    cx: &mut App,
) {
    let hub = hub.read(cx);
    let LinkState::Failed(error @ Error::Refused(Refusal::SshTunnel { .. })) = hub.state(key)
    else {
        return;
    };
    let Some(target) = hub.profile(key.connection).map(Target::from) else {
        return;
    };
    if window.has_dialog(cx) {
        return;
    }
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let strings = tr(cx);
        let theme = Theme::of(cx);
        let said = div()
            .id("ssh-output")
            .max_h(size::dialog_width(cx) * 0.6)
            .overflow_y_scroll()
            .p(size::PADDING)
            .border_1()
            .border_color(theme.palette.strong_border)
            .rounded(theme.shape.radius)
            .bg(theme.palette.content_color)
            .font_family(theme.code_font.clone())
            .child(strings.error(&error));
        let footer = div()
            .flex()
            .gap(size::BAR_GAP)
            .children(run_once_command(&error).map(|command| copy_command_button(command, cx)))
            .child(
                Button::new("ssh-close")
                    .primary()
                    .label(strings.close())
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
        dialog
            .title(strings.tunnel_failed_title())
            .width(size::dialog_width(cx))
            .on_confirm(|_, _| true)
            .child(dialogs::target_line(&target))
            .child(said)
            .footer(footer)
    });
}

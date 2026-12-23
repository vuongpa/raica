use gpui::{Action, FocusHandle, KeyBinding, Keystroke, SharedString, Window};

pub fn shortcut_text(keystroke: &Keystroke) -> SharedString {
    let modifiers = &keystroke.modifiers;
    let mac = cfg!(target_os = "macos");
    let mut parts: Vec<String> = Vec::new();
    for (pressed, apple, other) in [
        (modifiers.control, "⌃", "Ctrl"),
        (modifiers.alt, "⌥", "Alt"),
        (modifiers.shift, "⇧", "Shift"),
        (modifiers.platform, "⌘", "Super"),
    ] {
        if pressed {
            parts.push(if mac { apple } else { other }.to_string());
        }
    }
    parts.push(key_text(&keystroke.key, mac));
    parts.join(if mac { "" } else { "+" }).into()
}

fn key_text(key: &str, mac: bool) -> String {
    match key {
        "enter" if mac => "↩".into(),
        "enter" => "Enter".into(),
        "escape" => "Esc".into(),
        "delete" => "Del".into(),
        "insert" => "Ins".into(),
        "backspace" => "Backspace".into(),
        "space" => "Space".into(),
        "tab" => "Tab".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        "pageup" => "PgUp".into(),
        "pagedown" => "PgDn".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        other => {
            let mut chars = other.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
    }
}

pub(crate) fn primary_shortcut(mac: &'static str, other: &'static str) -> Option<SharedString> {
    let source = if cfg!(target_os = "macos") {
        mac
    } else {
        other
    };
    Keystroke::parse(source)
        .ok()
        .map(|keystroke| shortcut_text(&keystroke))
}

fn binding_text(binding: &KeyBinding) -> SharedString {
    binding
        .keystrokes()
        .iter()
        .map(|keystroke| shortcut_text(keystroke.inner()).to_string())
        .collect::<Vec<_>>()
        .join(" ")
        .into()
}

pub fn action_shortcut(
    action: &dyn Action,
    focus: Option<&FocusHandle>,
    window: &Window,
) -> Option<SharedString> {
    focus
        .and_then(|focus| window.highest_precedence_binding_for_action_in(action, focus))
        .or_else(|| window.highest_precedence_binding_for_action(action))
        .map(|binding| binding_text(&binding))
}

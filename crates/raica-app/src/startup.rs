use std::{any::Any, ffi::OsString, process};

const GPU_HELP: &str = "Raica draws with Vulkan, or OpenGL through EGL. Install a driver:
  Ubuntu, Debian:  sudo apt install mesa-vulkan-drivers libvulkan1
  Fedora:          sudo dnf install mesa-vulkan-drivers vulkan-loader
  Arch:            sudo pacman -S vulkan-icd-loader vulkan-intel (or vulkan-radeon, nvidia-utils)
`vulkaninfo --summary` lists the devices the system can see.";

pub enum Failure {
    NoDisplay,
    Display(String),
    Window(String),
}

impl Failure {
    pub fn explain(&self) -> String {
        let (problem, fix) = match self {
            Failure::NoDisplay => (
                "neither WAYLAND_DISPLAY nor DISPLAY is set".to_string(),
                "Start Raica from a terminal or menu inside a Wayland or X11 desktop session.",
            ),
            Failure::Display(detail) => (
                detail.clone(),
                "Check that WAYLAND_DISPLAY or DISPLAY names a running session that you may use.",
            ),
            Failure::Window(detail) if cfg!(target_os = "linux") => (detail.clone(), GPU_HELP),
            Failure::Window(detail) => (detail.clone(), "Raica needs a Mac with Metal."),
        };
        format!("Raica could not open a window: {problem}\n{fix}")
    }

    pub fn exit(self) -> ! {
        eprintln!("{}", self.explain());
        process::exit(1);
    }
}

pub fn has_display(wayland: Option<OsString>, x11: Option<OsString>) -> bool {
    [wayland, x11]
        .into_iter()
        .any(|name| name.is_some_and(|name| !name.is_empty()))
}

pub fn panic_text(panic: &(dyn Any + Send)) -> String {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("the display server could not be reached")
        .to_string()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::{Failure, has_display};

    #[test]
    fn an_empty_display_name_is_not_a_display() {
        let named = |name: &str| Some(OsString::from(name));
        assert!(!has_display(None, None));
        assert!(!has_display(named(""), named("")));
        assert!(has_display(named("wayland-0"), None));
        assert!(has_display(None, named(":0")));
    }

    #[test]
    fn a_failure_says_what_happened_and_what_to_do() {
        let told = Failure::Window("No GPU adapters found".into()).explain();
        assert!(told.starts_with("Raica could not open a window: No GPU adapters found\n"));
        assert!(told.lines().count() > 1);
    }
}

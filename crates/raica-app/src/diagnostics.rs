use std::{env, fs};

use gpui::GpuSpecs;

pub fn report(compositor: &str, gpu: Option<&GpuSpecs>) -> String {
    let desktop = env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .filter(|desktop| !desktop.is_empty())
        .map(|desktop| format!(", {desktop}"))
        .unwrap_or_default();
    let display = if compositor.is_empty() {
        String::new()
    } else {
        format!("Display: {compositor}{desktop}\n")
    };
    format!(
        "Raica {}\nOS: {} ({})\n{display}GPU: {}\n",
        env!("CARGO_PKG_VERSION"),
        os_name(),
        env::consts::ARCH,
        gpu.map_or_else(|| "unknown".to_string(), describe_gpu),
    )
}

fn describe_gpu(gpu: &GpuSpecs) -> String {
    let software = if gpu.is_software_emulated {
        ", software rendering"
    } else {
        ""
    };
    format!(
        "{}, {} {}{software}",
        gpu.device_name, gpu.driver_name, gpu.driver_info
    )
}

fn os_name() -> String {
    let named = if cfg!(target_os = "macos") {
        fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist")
            .ok()
            .and_then(|plist| mac_version(&plist).map(|version| format!("macOS {version}")))
    } else {
        fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|release| pretty_name(&release).map(str::to_string))
    };
    named.unwrap_or_else(|| env::consts::OS.to_string())
}

fn pretty_name(release: &str) -> Option<&str> {
    release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map(|name| name.trim_matches(['"', '\'']))
        .filter(|name| !name.is_empty())
}

fn mac_version(plist: &str) -> Option<&str> {
    let (_, after) = plist.split_once("<key>ProductVersion</key>")?;
    let (_, value) = after.split_once("<string>")?;
    value.split_once("</string>").map(|(version, _)| version)
}

#[cfg(test)]
mod tests {
    use gpui::GpuSpecs;

    use super::{mac_version, pretty_name, report};

    #[test]
    fn reads_the_system_name() {
        let release = "NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04 LTS\"\n";
        assert_eq!(pretty_name(release), Some("Ubuntu 24.04 LTS"));
        assert_eq!(pretty_name("NAME=Arch\n"), None);
        let plist = "<key>ProductVersion</key>\n\t<string>15.2</string>";
        assert_eq!(mac_version(plist), Some("15.2"));
    }

    #[test]
    fn names_the_version_and_the_gpu() {
        let gpu = GpuSpecs {
            is_software_emulated: true,
            device_name: "llvmpipe".into(),
            driver_name: "llvmpipe".into(),
            driver_info: "Mesa 25.0".into(),
        };
        let told = report("X11", Some(&gpu));
        assert!(told.starts_with(&format!("Raica {}\n", env!("CARGO_PKG_VERSION"))));
        assert!(told.contains("GPU: llvmpipe, llvmpipe Mesa 25.0, software rendering\n"));
        assert!(told.contains("Display: X11"));
    }
}

use raica_domain::Language;

use crate::i18n::strings;

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Window,
    Mcp,
    Version,
    Help,
    Unknown(String),
}

pub fn parse(arguments: impl IntoIterator<Item = String>) -> Command {
    let mut arguments = arguments
        .into_iter()
        .filter(|argument| !argument.starts_with("-psn_"));
    let Some(first) = arguments.next() else {
        return Command::Window;
    };
    let command = match first.as_str() {
        "mcp" => Command::Mcp,
        "--version" | "-V" => Command::Version,
        "--help" | "-h" => Command::Help,
        _ => return Command::Unknown(first),
    };
    match arguments.next() {
        None => command,
        Some(next) if next == "--help" || next == "-h" => Command::Help,
        Some(next) => Command::Unknown(next),
    }
}

pub fn language(locale: Option<&str>) -> Language {
    match locale {
        Some(locale) if locale.starts_with("vi") => Language::Vietnamese,
        _ => Language::English,
    }
}

fn system_language() -> Language {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty());
    language(locale.as_deref())
}

pub fn version() -> String {
    format!("raica {}", env!("CARGO_PKG_VERSION"))
}

pub fn print_help() {
    println!(
        "{}\n\n{}",
        version(),
        strings(system_language()).command_help()
    );
}

pub fn refuse(argument: &str) -> ! {
    eprintln!("{}", strings(system_language()).unknown_argument(argument));
    std::process::exit(2);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(arguments: &[&str]) -> Command {
        parse(arguments.iter().map(|argument| argument.to_string()))
    }

    #[test]
    fn only_a_bare_launch_opens_the_window() {
        assert_eq!(parsed(&[]), Command::Window);
        assert_eq!(parsed(&["-psn_0_12345"]), Command::Window);
        assert_eq!(parsed(&["mcp"]), Command::Mcp);
        assert_eq!(parsed(&["--version"]), Command::Version);
        assert_eq!(parsed(&["-V"]), Command::Version);
        assert_eq!(parsed(&["--help"]), Command::Help);
        assert_eq!(parsed(&["mcp", "--help"]), Command::Help);
        assert_eq!(parsed(&["mpc"]), Command::Unknown("mpc".into()));
        assert_eq!(parsed(&["mcp", "now"]), Command::Unknown("now".into()));
    }
}

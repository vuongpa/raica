mod help;
mod pickers;
mod scripts;
mod settings;
mod shell;
mod status;
mod toolbar;
mod work_tab;

pub use shell::Workbench;

use raica_domain::Environment;
use raica_ui::theme::Tone;

pub fn environment_tone(environment: Environment) -> Option<Tone> {
    match environment {
        Environment::Local | Environment::Dev => None,
        Environment::Staging => Some(Tone::Warning),
        Environment::Prod => Some(Tone::Danger),
    }
}

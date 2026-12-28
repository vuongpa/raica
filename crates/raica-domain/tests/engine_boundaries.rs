use std::{
    fs,
    path::{Path, PathBuf},
};

use raica_domain::Engine;

const MAY_NAME_AN_ENGINE: [&str; 9] = [
    "raica-domain/src/profile.rs",
    "raica-domain/src/url.rs",
    "raica-domain/src/import.rs",
    "raica-drivers/src/postgres/",
    "raica-drivers/src/mysql/",
    "raica-drivers/src/sqlite/",
    "raica-drivers/src/oracle/",
    "raica-drivers/src/mongo/",
    "raica-drivers/src/redis/",
];

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

fn named_engines(source: &str) -> Vec<(usize, &str)> {
    let shipped = source
        .split("#[cfg(test)]\nmod ")
        .next()
        .unwrap_or_default();
    let mut wanted: Vec<String> = Engine::ALL
        .iter()
        .map(|engine| format!("{engine:?}"))
        .collect();
    wanted.extend(["{".to_string(), "*".to_string()]);
    shipped
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            line.match_indices("Engine::").any(|(at, path)| {
                let own_word = !line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
                let rest = &line[at + path.len()..];
                own_word && wanted.iter().any(|name| rest.starts_with(name.as_str()))
            })
        })
        .map(|(index, line)| (index + 1, line.trim()))
        .collect()
}

#[test]
fn only_profiles_and_drivers_name_an_engine() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for entry in fs::read_dir(&crates).unwrap() {
        let source = entry.unwrap().path().join("src");
        if source.is_dir() {
            sources(&source, &mut files);
        }
    }
    assert!(files.len() > 100, "{}", files.len());

    let mut broken = Vec::new();
    for file in files {
        let path = file
            .strip_prefix(&crates)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let allowed = MAY_NAME_AN_ENGINE
            .iter()
            .any(|prefix| path.starts_with(prefix));
        if allowed || path.ends_with("/tests.rs") {
            continue;
        }
        let source = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
        broken.extend(
            named_engines(&source)
                .into_iter()
                .map(|(line, text)| format!("{path}:{line}: {text}")),
        );
    }
    assert!(
        broken.is_empty(),
        "read engine.capabilities() instead of naming an engine:\n{}",
        broken.join("\n")
    );
}

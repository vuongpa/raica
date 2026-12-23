use std::{
    fs,
    path::{Path, PathBuf},
};

fn entries(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    found.sort();
    found
}

fn is_data_sources(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("data-sources") && name.ends_with(".json"))
}

pub fn dbeaver_data_sources(home: &Path, data_home: Option<PathBuf>) -> Vec<PathBuf> {
    [
        data_home.unwrap_or_else(|| home.join(".local/share")),
        home.join(".var/app/io.dbeaver.DBeaverCommunity/data"),
        home.join("snap/dbeaver-ce/current/.local/share"),
        home.join("Library"),
    ]
    .iter()
    .flat_map(|root| {
        let mut projects = entries(&root.join("DBeaverData/workspace6"));
        projects.sort_by_key(|project| !project.ends_with("General"));
        projects
    })
    .flat_map(|project| entries(&project.join(".dbeaver")))
    .filter(|path| is_data_sources(path))
    .collect()
}

pub fn pgpass_file(home: &Path, chosen: Option<PathBuf>) -> PathBuf {
    chosen.unwrap_or_else(|| home.join(".pgpass"))
}

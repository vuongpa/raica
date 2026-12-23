use std::{fs, path::PathBuf};

use raica_domain::ConnectionId;
use raica_store::{dbeaver_data_sources, pgpass_file};

#[test]
fn finds_every_data_sources_file_of_a_dbeaver_workspace_and_nothing_else() {
    let home = std::env::temp_dir().join(format!("raica-foreign-{}", ConnectionId::new().0));
    let workspace = home.join(".local/share/DBeaverData/workspace6");
    let files = [
        "Alpha/.dbeaver/data-sources.json",
        "General/.dbeaver/data-sources.json",
        "General/.dbeaver/data-sources-team.json",
        "General/.dbeaver/credentials-config.json",
        "General/.dbeaver/data-sources.json.bak",
    ];
    for file in files {
        let path = workspace.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "{}").unwrap();
    }
    let found: Vec<PathBuf> = dbeaver_data_sources(&home, None);
    let relative: Vec<_> = found
        .iter()
        .map(|path| path.strip_prefix(&workspace).unwrap().to_path_buf())
        .collect();
    assert_eq!(
        relative,
        [
            "General/.dbeaver/data-sources-team.json",
            "General/.dbeaver/data-sources.json",
            "Alpha/.dbeaver/data-sources.json",
        ]
        .map(PathBuf::from)
    );
    assert!(dbeaver_data_sources(&home, Some(home.join("elsewhere"))).is_empty());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn pgpass_is_the_named_file_or_the_one_in_the_home_directory() {
    let home = PathBuf::from("/home/someone");
    assert_eq!(pgpass_file(&home, None), home.join(".pgpass"));
    assert_eq!(
        pgpass_file(&home, Some("/srv/pgpass".into())),
        PathBuf::from("/srv/pgpass")
    );
}

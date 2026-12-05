//! Support for the rebuilt Epic Games Launcher ("Early Preview", released October 2026).
//!
//! The new launcher is installed per user and does not write `.item` manifests to
//! `C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests`. Instead it keeps its data in
//! `%LOCALAPPDATA%\com.epicgames.eglv2`:
//!
//! * `installations.jsonl`: an append-only log of installed games. The first line is a header,
//!   every other line is a snapshot of one installation. Later lines for the same
//!   `installationId` replace earlier ones.
//! * `cache\prod\catalog-cache.json`: catalog data, including each game's display title,
//!   keyed by catalog item id.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use super::ManifestItem;

const INSTALLATIONS_FILE: &str = "installations.jsonl";
const INSTALLATIONS_BACKUP_FILE: &str = "installations.jsonl.prev";

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
struct InstallationRecord {
    installation_id: String,
    dir: String,
    #[serde(default)]
    complete: bool,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    namespace: String,
    #[serde(default)]
    item_id: String,
    #[serde(default)]
    artifact_id: String,
    #[serde(default)]
    launch_executable: String,
}

impl InstallationRecord {
    /// A game counts as installed once a build has finished installing. While an update is
    /// downloading the record is not `complete`, but it still has the previous `version`
    /// and the game can still be played.
    fn is_installed(&self) -> bool {
        self.complete || self.version.as_deref().is_some_and(|v| !v.is_empty())
    }

    fn is_for_this_platform(&self) -> bool {
        match self.platform.as_deref() {
            None | Some("") => true,
            Some(platform) => platform.eq_ignore_ascii_case("Windows"),
        }
    }
}

#[derive(Deserialize, Default)]
struct CatalogCache {
    #[serde(default)]
    items: HashMap<String, CatalogEntry>,
}

#[derive(Deserialize)]
struct CatalogEntry {
    #[serde(default)]
    item: Option<CatalogItem>,
}

#[derive(Deserialize)]
struct CatalogItem {
    #[serde(default)]
    title: Option<String>,
}

/// Reads the installed games of the new launcher from its data folder
/// (`%LOCALAPPDATA%\com.epicgames.eglv2`).
pub(crate) fn get_new_launcher_manifests(data_dir: &Path) -> Vec<ManifestItem> {
    let installations = read_installations(data_dir);
    if installations.is_empty() {
        return vec![];
    }
    let titles = std::fs::read_to_string(catalog_cache_path(data_dir))
        .map(|content| parse_catalog_titles(&content))
        .unwrap_or_default();
    installations
        .into_iter()
        .map(|record| to_manifest_item(record, &titles))
        .collect()
}

fn read_installations(data_dir: &Path) -> Vec<InstallationRecord> {
    // The launcher keeps the previous version of the file next to it; fall back to that if
    // the main file is missing or was caught mid-write.
    for file in [INSTALLATIONS_FILE, INSTALLATIONS_BACKUP_FILE] {
        if let Ok(content) = std::fs::read_to_string(data_dir.join(file)) {
            let installations = parse_installations(&content);
            if !installations.is_empty() {
                return installations;
            }
        }
    }
    vec![]
}

fn catalog_cache_path(data_dir: &Path) -> PathBuf {
    data_dir
        .join("cache")
        .join("prod")
        .join("catalog-cache.json")
}

/// Returns the latest snapshot of every installed game, in the order they first appear.
fn parse_installations(content: &str) -> Vec<InstallationRecord> {
    let mut order: Vec<String> = vec![];
    let mut latest: HashMap<String, InstallationRecord> = HashMap::new();
    for line in content.lines() {
        // The header line (and anything else we don't understand) has no installationId
        // and is skipped.
        let Ok(record) = serde_json::from_str::<InstallationRecord>(line.trim()) else {
            continue;
        };
        if record.installation_id.is_empty() {
            continue;
        }
        if !latest.contains_key(&record.installation_id) {
            order.push(record.installation_id.clone());
        }
        latest.insert(record.installation_id.clone(), record);
    }
    order
        .into_iter()
        .filter_map(|id| latest.remove(&id))
        .filter(|record| record.is_installed() && record.is_for_this_platform())
        .collect()
}

fn parse_catalog_titles(content: &str) -> HashMap<String, String> {
    serde_json::from_str::<CatalogCache>(content)
        .unwrap_or_default()
        .items
        .into_iter()
        .filter_map(|(id, entry)| {
            let title = entry.item?.title?;
            let title = title.trim().to_string();
            (!title.is_empty()).then_some((id, title))
        })
        .collect()
}

fn to_manifest_item(record: InstallationRecord, titles: &HashMap<String, String>) -> ManifestItem {
    let display_name = titles
        .get(&record.item_id)
        .cloned()
        .unwrap_or_else(|| record.artifact_id.clone());
    ManifestItem {
        launch_executable: record.launch_executable,
        manifest_location: record.dir.clone(),
        display_name,
        install_location: record.dir,
        app_name: record.artifact_id,
        catalog_namespace: record.namespace,
        catalog_item_id: record.item_id,
        is_managed: false,
        expected_dlc: None,
        safe_launch: false,
        launcher_path: None,
        compat_folder: None,
    }
}

#[cfg(test)]
mod tests {
    //Okay to unwrap in tests
    #![allow(clippy::unwrap_in_result)]
    #![allow(clippy::unwrap_used)]
    use super::*;

    const INSTALLATIONS: &str = include_str!("example_installations.jsonl");
    const CATALOG: &str = include_str!("example_catalog_cache.json");

    #[test]
    fn keeps_latest_snapshot_per_installation() {
        let installations = parse_installations(INSTALLATIONS);
        let ids: Vec<&str> = installations
            .iter()
            .map(|r| r.installation_id.as_str())
            .collect();
        // GAME_B is still downloading its first install, GAME_D is a macOS install
        assert_eq!(ids, vec!["GAME_A", "GAME_C"]);
        // GAME_A has a later snapshot with an update in progress; it is still playable
        assert_eq!(
            installations.first().unwrap().version.as_deref(),
            Some("1.1.0")
        );
    }

    #[test]
    fn reads_titles_from_catalog() {
        let titles = parse_catalog_titles(CATALOG);
        assert_eq!(
            titles
                .get("4fe75bbc5a674f4f9b356b5c90567da5")
                .map(String::as_str),
            Some("Fortnite")
        );
        assert_eq!(
            titles
                .get("8a7a5f19c5bd4a1d9c1ef34d0ab2a3a1")
                .map(String::as_str),
            Some("Manifold Garden")
        );
    }

    #[test]
    fn builds_manifest_items() {
        let titles = parse_catalog_titles(CATALOG);
        let items: Vec<ManifestItem> = parse_installations(INSTALLATIONS)
            .into_iter()
            .map(|r| to_manifest_item(r, &titles))
            .collect();

        let fortnite = items.first().unwrap();
        assert_eq!(fortnite.display_name, "Fortnite");
        assert_eq!(fortnite.app_name, "Fortnite");
        assert_eq!(fortnite.catalog_namespace, "fn");
        assert_eq!(
            fortnite.get_key(),
            "fn-4fe75bbc5a674f4f9b356b5c90567da5-Fortnite"
        );
        #[cfg(target_os = "windows")]
        assert_eq!(
            fortnite.raw_exe_path(),
            "C:\\Users\\Player\\Epic Games\\Fortnite\\FortniteGame\\Binaries\\Win64\\FortniteBootstrapper.exe"
        );

        // No title in the catalog cache: fall back to the AppName
        assert_eq!(items.len(), 2);
        let unknown = items.last().unwrap();
        assert_eq!(unknown.display_name, "LorikeetStaging");
    }

    #[test]
    fn ignores_garbage() {
        assert!(parse_installations("not json\n{}\n").is_empty());
        assert!(parse_catalog_titles("not json").is_empty());
    }
}

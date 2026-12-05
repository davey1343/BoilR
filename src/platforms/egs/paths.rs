use std::path::PathBuf;

#[derive(Default, Clone, Debug)]
pub struct EpicPaths {
    pub(crate) launcher_path: PathBuf,
    pub(crate) compat_folder_path: Option<PathBuf>,
    pub(crate) manifest_folder_path: PathBuf,
}

/// Locations of the rebuilt, per-user Epic Games Launcher (October 2026 onwards).
/// Only looked for on Windows.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Clone, Debug)]
pub struct NewLauncherPaths {
    pub(crate) launcher_path: PathBuf,
    /// `%LOCALAPPDATA%\com.epicgames.eglv2`
    pub(crate) data_dir: PathBuf,
}

/// Locations of the legacy, machine-wide Epic Games Launcher.
pub fn get_locations() -> Option<EpicPaths> {
    #[cfg(target_family = "unix")]
    {
        unix::get_locations()
    }
    #[cfg(target_os = "windows")]
    {
        windows::get_locations()
    }
}

pub fn get_new_launcher_locations() -> Option<NewLauncherPaths> {
    #[cfg(target_family = "unix")]
    {
        None
    }
    #[cfg(target_os = "windows")]
    {
        windows::get_new_launcher_locations()
    }
}

/// Gets the executable from a shell open command such as
/// `"C:\Program Files\Epic\EpicGamesLauncher.exe" %1` or `"C:\...\EpicGamesLauncher.exe" "%1"`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn exe_from_command(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let exe = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => command.split(" %").next()?.trim(),
    };
    (!exe.is_empty()).then(|| PathBuf::from(exe))
}

#[cfg(test)]
mod tests {
    use super::exe_from_command;
    use std::path::PathBuf;

    #[test]
    fn parses_launcher_commands() {
        assert_eq!(
            exe_from_command(
                r#""C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe" %1"#
            ),
            Some(PathBuf::from(
                r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe"
            ))
        );
        assert_eq!(
            exe_from_command(
                r#""C:\Users\Player\AppData\Local\Epic Games\Launcher\EpicGamesLauncher.exe" "%1""#
            ),
            Some(PathBuf::from(
                r"C:\Users\Player\AppData\Local\Epic Games\Launcher\EpicGamesLauncher.exe"
            ))
        );
        assert_eq!(
            exe_from_command(r"C:\Epic\EpicGamesLauncher.exe %1"),
            Some(PathBuf::from(r"C:\Epic\EpicGamesLauncher.exe"))
        );
        assert_eq!(exe_from_command(""), None);
    }
}

#[cfg(target_family = "unix")]
mod unix {
    use super::EpicPaths;
    use std::path::Path;

    pub fn get_locations() -> Option<EpicPaths> {
        if let Ok(home) = std::env::var("HOME") {
            let compat_folder_path = Path::new(&home)
                .join(".steam")
                .join("steam")
                .join("steamapps")
                .join("compatdata");

            if let Ok(compat_folder) = std::fs::read_dir(compat_folder_path) {
                for dir in compat_folder.flatten() {
                    let binary_path = dir
                        .path()
                        .join("pfx")
                        .join("drive_c")
                        .join("Program Files (x86)")
                        .join("Epic Games")
                        .join("Launcher")
                        .join("Portal")
                        .join("Binaries");
                    if binary_path.exists() {
                        let launcher_path = if binary_path
                            .join("Win32")
                            .join("EpicGamesLauncher.exe")
                            .exists()
                        {
                            binary_path.join("Win32").join("EpicGamesLauncher.exe")
                        } else {
                            binary_path.join("Win64").join("EpicGamesLauncher.exe")
                        };
                        if launcher_path.exists() {
                            //We found a launcher, lets find the manifests

                            let manifest_folder_path = dir
                                .path()
                                .join("pfx")
                                .join("drive_c")
                                .join("ProgramData")
                                .join("Epic")
                                .join("EpicGamesLauncher")
                                .join("Data")
                                .join("Manifests");
                            if manifest_folder_path.exists() {
                                //We found all we need
                                return Some(EpicPaths {
                                    launcher_path,
                                    compat_folder_path: Some(dir.path()),
                                    manifest_folder_path,
                                });
                            }
                        }
                    }
                }
            }
        }
        None
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use super::{exe_from_command, EpicPaths, NewLauncherPaths};
    use std::{
        env,
        path::{Path, PathBuf},
    };

    fn manifest_location_from_registry() -> Option<PathBuf> {
        use winreg::enums::*;
        use winreg::RegKey;

        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        if let Ok(launcher) =
            hklm.open_subkey("SOFTWARE\\WOW6432Node\\Epic Games\\EpicGamesLauncher")
        {
            let path_string: Result<String, _> = launcher.get_value("AppDataPath");
            if let Ok(path_string) = path_string {
                let path = Path::new(&path_string).join("Manifests");
                if path.exists() {
                    return Some(path);
                }
            }
        }
        None
    }

    fn guess_default_launcher_location() -> PathBuf {
        let key = "SYSTEMDRIVE";
        let system_drive = env::var(key).unwrap_or_else(|_| String::from("c:"));
        Path::new(format!("{}\\", system_drive).as_str())
            .join("Program Files (x86)")
            .join("Epic Games")
            .join("Launcher")
            .join("Portal")
            .join("Binaries")
            .join("Win64")
            .join("EpicGamesLauncher.exe")
    }

    fn launcher_location_from_registry() -> Option<PathBuf> {
        use winreg::enums::*;
        use winreg::RegKey;

        launcher_from_protocol_handler(RegKey::predef(HKEY_LOCAL_MACHINE))
    }

    /// The `com.epicgames.launcher://` handler under `<root>\SOFTWARE\Classes`.
    fn launcher_from_protocol_handler(root: winreg::RegKey) -> Option<PathBuf> {
        root.open_subkey("SOFTWARE\\Classes\\com.epicgames.launcher\\shell\\open\\command")
            .ok()
            .and_then(|launcher| launcher.get_value("").ok())
            .and_then(|value: String| exe_from_command(&value))
            .filter(|path| path.exists())
    }

    fn local_app_data() -> Option<PathBuf> {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    }

    /// The new launcher is installed per user and registers its protocol handler under HKCU.
    pub fn get_new_launcher_locations() -> Option<NewLauncherPaths> {
        use winreg::enums::*;
        use winreg::RegKey;

        let local_app_data = local_app_data()?;
        let data_dir = local_app_data.join("com.epicgames.eglv2");
        if !data_dir.exists() {
            return None;
        }
        let launcher_path = launcher_from_protocol_handler(RegKey::predef(HKEY_CURRENT_USER))
            .or_else(|| {
                Some(
                    local_app_data
                        .join("Epic Games")
                        .join("Launcher")
                        .join("EpicGamesLauncher.exe"),
                )
                .filter(|path| path.exists())
            })?;
        Some(NewLauncherPaths {
            launcher_path,
            data_dir,
        })
    }

    fn guess_default_manifest_location() -> PathBuf {
        let key = "SYSTEMDRIVE";
        let system_drive = env::var(key).unwrap_or_else(|_| String::from("c:"));
        Path::new(format!("{}\\", system_drive).as_str())
            .join("ProgramData")
            .join("Epic")
            .join("EpicGamesLauncher")
            .join("Data")
            .join("Manifests")
    }

    pub fn get_locations() -> Option<EpicPaths> {
        {
            let manifest_folder_path =
                manifest_location_from_registry().unwrap_or_else(guess_default_manifest_location);
            let launcer_path =
                launcher_location_from_registry().unwrap_or_else(guess_default_launcher_location);
            if launcer_path.exists() && manifest_folder_path.exists() {
                Some(EpicPaths {
                    compat_folder_path: None,
                    manifest_folder_path,
                    launcher_path: launcer_path,
                })
            } else {
                None
            }
        }
    }
}

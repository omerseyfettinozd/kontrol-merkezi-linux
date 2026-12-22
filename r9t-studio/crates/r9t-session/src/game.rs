//! Game detection from window events: Steam app classes, Wine/Proton and Steam
//! library executables (`/proc/<pid>/exe`, read once per event).

pub fn is_game(class: &str, exe: Option<&str>) -> bool {
    let c = class.to_ascii_lowercase();
    if c.starts_with("steam_app_") || c == "gamescope" || c.ends_with(".exe") {
        return true;
    }
    match exe {
        Some(e) => {
            let e = e.to_ascii_lowercase();
            // Proton/Wine installs only: a bare "proton" also matched Proton VPN and Mail.
            const DIRS: [&str; 7] = ["/steamapps/common/", "/compatibilitytools.d/", "/lutris/runners/wine/", "/lutris/runners/proton/", "/heroic/tools/wine/", "/heroic/tools/proton/", "/bottles/runners/"];
            DIRS.iter().any(|d| e.contains(d)) || e.ends_with("/wine64-preloader") || e.ends_with("/wine-preloader")
        }
        None => false,
    }
}

pub fn exe_of(pid: u32) -> Option<String> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok().map(|p| p.to_string_lossy().into_owned())
}

/// Game windows in a `j/clients` reply: (address as socket2 sends it, class, exe).
pub fn open_games(clients: &serde_json::Value, exe_of: impl Fn(u32) -> Option<String>) -> Vec<(String, String, String)> {
    clients
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let address = c["address"].as_str()?;
            let class = c["class"].as_str()?;
            let exe = c["pid"].as_u64().and_then(|p| exe_of(u32::try_from(p).ok()?));
            is_game(class, exe.as_deref()).then(|| (address.trim_start_matches("0x").to_owned(), class.to_owned(), exe.unwrap_or_default()))
        })
        .collect()
}

/// Installed Steam games from `steamapps/appmanifest_*.acf` (all library folders).
pub fn steam_games() -> Vec<serde_json::Value> {
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let mut libs = vec![home.join(".local/share/Steam/steamapps"), home.join(".steam/steam/steamapps")];
    if let Ok(vdf) = std::fs::read_to_string(home.join(".local/share/Steam/steamapps/libraryfolders.vdf")) {
        for line in vdf.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("\"path\"") {
                let path = rest.trim().trim_matches('"').replace("\\\\", "\\");
                libs.push(std::path::PathBuf::from(path).join("steamapps"));
            }
        }
    }
    let field = |text: &str, key: &str| {
        text.lines().find_map(|l| {
            let l = l.trim();
            let rest = l.strip_prefix(&format!("\"{key}\""))?;
            Some(rest.trim().trim_matches('"').to_owned())
        })
    };
    let mut seen = std::collections::BTreeMap::new();
    for lib in libs {
        let Ok(rd) = std::fs::read_dir(&lib) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            let (Some(app), Some(title)) = (field(&text, "appid"), field(&text, "name")) else { continue };
            let lower = title.to_ascii_lowercase();
            if ["proton", "steam linux runtime", "steamworks", "redistributable"].iter().any(|k| lower.contains(k)) {
                continue;
            }
            let dir = field(&text, "installdir").map(|d| lib.join("common").join(d).to_string_lossy().into_owned());
            seen.insert(app.clone(), serde_json::json!({"appid": app, "name": title, "dir": dir, "class": format!("steam_app_{app}")}));
        }
    }
    seen.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_windows_are_scanned() {
        let clients = serde_json::json!([
            {"address": "0x55d1", "class": "steam_app_730", "pid": 10},
            {"address": "0x55d2", "class": "kitty", "pid": 11},
            {"address": "0x55d3", "class": "x", "pid": -1},
        ]);
        let got = open_games(&clients, |p| (p == 10).then(|| "/g/cs2".to_owned()));
        assert_eq!(got, vec![("55d1".to_owned(), "steam_app_730".to_owned(), "/g/cs2".to_owned())]);
    }

    #[test]
    fn classification() {
        assert!(is_game("steam_app_730", None));
        assert!(is_game("cs2", Some("/home/u/.local/share/Steam/steamapps/common/Counter-Strike Global Offensive/game/bin/linuxsteamrt64/cs2")));
        assert!(is_game("battle.net.exe", None));
        assert!(is_game("x", Some("/usr/lib/wine/x86_64-unix/wine64-preloader")));
        assert!(!is_game("kitty", Some("/usr/bin/kitty")));
        assert!(!is_game("steam", Some("/usr/lib/steam/steam")));
        assert!(is_game("x", Some("/home/u/.steam/root/compatibilitytools.d/GE-Proton10-4/files/bin/wine64")));
        assert!(is_game("x", Some("/usr/share/steam/compatibilitytools.d/proton-cachyos/files/bin/wine")));
        assert!(is_game("x", Some("/home/u/.config/heroic/tools/proton/GE/files/bin/wine64")));
        assert!(!is_game("protonvpn-app", Some("/usr/bin/protonvpn-app")));
        assert!(!is_game("Proton Mail", Some("/opt/proton-mail/Proton Mail")));
    }
}

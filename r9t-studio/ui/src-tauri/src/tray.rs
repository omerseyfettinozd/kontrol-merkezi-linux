//! StatusNotifierItem tray (ksni). Tauri's tray backend cannot do this on Linux:
//! tray-icon 0.25 makes `set_tooltip` a no-op there, and plan Faz 4 wants the
//! temperatures in the tooltip. ksni speaks SNI over D-Bus directly (Waybar, KDE).

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use ksni::{Category, Icon, MenuItem, ToolTip};
use r9t_protocol::presets::THERMAL_PRESETS;
use serde_json::json;
use tauri::image::Image;
use tauri::AppHandle;

/// Grey until the first snapshot arrives.
pub const IDLE: [u8; 3] = [110, 118, 129];
/// Balanced profile: `--sand` of the UI palette (the design has no blue).
pub const SAND: [u8; 3] = [211, 191, 174];

pub struct R9tTray {
    app: AppHandle,
    pub color: [u8; 3],
    /// First line is the tooltip title, the rest its description.
    pub tip: String,
}

/// The logo's dragon head simplified for 16 px bars (`icons/tray.svg`), tinted: the
/// colour encodes the power profile or a thermal alarm. ARGB32 in network byte order.
pub fn dragon(rgb: [u8; 3]) -> Icon {
    let png = Image::from_bytes(include_bytes!("../icons/tray.png")).expect("bundled tray icon");
    let data = png.rgba().as_chunks::<4>().0.iter().flat_map(|p| [p[3], rgb[0], rgb[1], rgb[2]]).collect();
    Icon { width: png.width() as i32, height: png.height() as i32, data }
}

fn split_tip(tip: &str) -> (String, String) {
    let (title, rest) = tip.split_once('\n').unwrap_or((tip, ""));
    (title.to_owned(), rest.to_owned())
}

impl ksni::Tray for R9tTray {
    fn id(&self) -> String {
        "r9t-studio".into()
    }
    fn title(&self) -> String {
        "R9T Studio".into()
    }
    fn category(&self) -> Category {
        Category::Hardware
    }
    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![dragon(self.color)]
    }
    fn tool_tip(&self) -> ToolTip {
        let (title, description) = split_tip(&self.tip);
        ToolTip { title, description, ..Default::default() }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        crate::show_main(&self.app);
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        fn item(label: &str, f: impl Fn(&AppHandle) + Send + 'static) -> MenuItem<R9tTray> {
            StandardItem { label: label.into(), activate: Box::new(move |t: &mut R9tTray| f(&t.app)), ..Default::default() }.into()
        }
        let mut menu = vec![item("R9T Studio'yu göster", crate::show_main)];
        let mut group = "";
        for p in &THERMAL_PRESETS {
            if p.group != group {
                group = p.group;
                menu.push(MenuItem::Separator);
            }
            let key = p.key;
            menu.push(item(p.name, move |app| crate::tray_call(app, "thermal_preset", json!({"preset": key}))));
        }
        menu.extend([
            MenuItem::Separator,
            item("Fanlar otomatik", |app| crate::tray_call(app, "auto", json!({}))),
            item("Çık", |app| app.exit(0)),
        ]);
        menu
    }
}

/// Readable name of `authority.active_profile`: a mode key, `senaryo:<name>`, or
/// already a user's own profile name.
pub fn mode_name(active: &str) -> &str {
    let key = match active {
        "senaryo:quiet" => "quiet",
        "senaryo:balanced" => "daily_cool",
        "senaryo:game" => "gaming_cool",
        "senaryo:turbo" => "turbo",
        other => other,
    };
    THERMAL_PRESETS.iter().find(|p| p.key == key).map_or(active, |p| p.name)
}

/// Registers the tray. Waits for a StatusNotifierWatcher that is not up yet (login
/// autostart before Waybar); `None` only if the session bus itself is unusable.
pub fn spawn(app: AppHandle) -> Option<Handle<R9tTray>> {
    let tray = R9tTray { app, color: IDLE, tip: "R9T Studio\nr9td bağlantısı bekleniyor".into() };
    match tray.assume_sni_available(true).spawn() {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("tepsi kaydedilemedi: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragon_is_tinted_argb_on_transparent() {
        let icon = dragon([63, 185, 80]);
        assert_eq!((icon.width, icon.height, icon.data.len()), (64, 64, 64 * 64 * 4));
        assert!(icon.data.as_chunks::<4>().0.iter().all(|p| p[1..] == [63, 185, 80]));
        assert!(icon.data.as_chunks::<4>().0.iter().filter(|p| p[0] == 255).count() > 600, "head is solid");
        assert_eq!(icon.data[63 * 4], 0, "corner is transparent");
    }

    #[test]
    fn active_profile_reads_as_a_mode_name() {
        assert_eq!(mode_name("balanced_cool"), "Dengeli");
        assert_eq!(mode_name("senaryo:balanced"), "Günlük");
        assert_eq!(mode_name("senaryo:game"), "Serin");
        assert_eq!(mode_name("Oyun - CPU Serin 3500"), "Oyun - CPU Serin 3500");
    }

    #[test]
    fn tip_splits_into_title_and_description() {
        assert_eq!(split_tip("R9T Studio · balanced\nCPU 60 °C · GPU 55 °C"), ("R9T Studio · balanced".into(), "CPU 60 °C · GPU 55 °C".into()));
        assert_eq!(split_tip("yalnız başlık"), ("yalnız başlık".into(), String::new()));
    }
}

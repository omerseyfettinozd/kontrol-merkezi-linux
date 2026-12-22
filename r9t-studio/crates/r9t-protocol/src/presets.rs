//! Measured legacy presets (docs/05 §2.4). Values are kept exactly.

use crate::profile::{Epp, FanCurve, FanSetting, PowerProfile, ProfileSettings};

pub struct ThermalPreset {
    pub key: &'static str,
    pub name: &'static str,
    pub short: &'static str,
    pub description: &'static str,
    /// `daily` or `game`.
    pub group: &'static str,
}

const fn mode(key: &'static str, name: &'static str, short: &'static str, group: &'static str, description: &'static str) -> ThermalPreset {
    ThermalPreset { key, name, short, description, group }
}

/// The modes shown to people, in this order (docs/17).
pub const THERMAL_PRESETS: [ThermalPreset; 8] = [
    mode("library", "Fısıltı", "kütüphane ve gece", "daily", "Sessiz ile aynı hızlar, fanlar daha da yavaş."),
    mode("quiet", "Sessiz", "ofis ve ders", "daily", "Hızlar düşük, fanları bilgisayar kendisi ayarlar."),
    mode("balanced_cool", "Dengeli", "ekran kartı 1.800 MHz", "daily", "İşlemci ve ekran kartı birlikte sınırlanır."),
    mode("daily_cool", "Günlük", "ekran kartı serbest", "daily", "İşlemci serin kalır, ekran kartı sınırsız çalışır."),
    mode("gaming_cool", "Serin", "ekran kartı 2.250 MHz", "game", "Uzun oyunlar için, fanlar serin tutar."),
    mode("smooth", "Akıcı", "ekran kartı serbest", "game", "İşlemci serin kalır, ekran kartı sınırsız, fanlar serin tutar."),
    mode("sweet_spot", "Güçlü", "ekran kartı 2.475 MHz", "game", "İşlemci güçlü çalışır, sınırlar ölçülmüş dengede."),
    mode("turbo", "Turbo", "sınırsız, fanlar tam hızda", "game", "Bütün sınırlar kalkar; yalnız prizde çalışır."),
];

/// Settings applied by a thermal preset.
pub fn thermal_preset(key: &str) -> Option<ProfileSettings> {
    // EPP is always set: power-profiles-daemon rewrites it only when the profile
    // changes, so a preset without it kept the previous preset's EPP. Every listed
    // mode sets the fan for the same reason: none inherits the previous mode's fan.
    let base = |power, boost, cpu, gpu, fan| ProfileSettings {
        power_profile: Some(power),
        boost_enabled: Some(boost),
        cpu_max_mhz: Some(cpu),
        gpu_max_mhz: Some(gpu),
        cpu_epp: Some(match power {
            PowerProfile::PowerSaver => Epp::Power,
            PowerProfile::Balanced => Epp::BalancePerformance,
            PowerProfile::Performance => Epp::Performance,
        }),
        fan: Some(fan),
        ..Default::default()
    };
    let curve = |name: &str| FanSetting::Preset { preset: name.into() };
    use PowerProfile::{Balanced, Performance, PowerSaver};
    Some(match key {
        "library" => base(PowerSaver, false, 1800, 1200, curve("quiet")),
        "quiet" => base(PowerSaver, false, 1800, 1200, FanSetting::Auto),
        "balanced_cool" => base(Balanced, false, 2400, 1800, FanSetting::Auto),
        "daily_cool" => base(Balanced, false, 2400, 0, FanSetting::Auto),
        // docs/16: with the GPU the bottleneck, a cooler CPU leaves the shared budget to it.
        "gaming_cool" => base(Balanced, false, 0, 2250, curve("cool")),
        "smooth" => base(Balanced, false, 2400, 0, curve("cool")),
        "sweet_spot" => base(Balanced, true, 4900, 2475, curve("cool")),
        "turbo" => base(Performance, true, 0, 0, FanSetting::Boost),
        // Not a listed mode: `r9tctl load-test` uses it to lift the limits and then
        // chooses the fans itself, so it leaves them as they are.
        "stock" => ProfileSettings { fan: None, ..base(Balanced, true, 0, 0, FanSetting::Auto) },
        _ => return None,
    })
}

pub enum FanPreset {
    Curve(FanCurve),
    Boost,
}

pub const FAN_PRESET_KEYS: [&str; 4] = ["quiet", "balanced", "cool", "maximum"];

pub fn fan_preset(key: &str) -> Option<FanPreset> {
    Some(match key {
        // Below ~75 °C the r9t_fan floor (25 → 50 % over CPU 60–75 °C) sets the duty.
        "quiet" => FanPreset::Curve(FanCurve::linear(&[[60, 25], [70, 30], [78, 50], [85, 100]])),
        "balanced" => FanPreset::Curve(FanCurve::linear(&[[45, 50], [60, 60], [75, 80], [85, 100]])),
        "cool" => FanPreset::Curve(FanCurve::linear(&[[45, 60], [60, 75], [75, 90], [85, 100]])),
        "maximum" => FanPreset::Boost,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_valid() {
        for p in &THERMAL_PRESETS {
            thermal_preset(p.key).unwrap().validate().unwrap();
        }
        for k in FAN_PRESET_KEYS {
            if let FanPreset::Curve(c) = fan_preset(k).unwrap() {
                c.validate().unwrap();
            }
        }
        assert!(thermal_preset("extreme").is_none());
    }

    /// The docs/17 table: order, names, groups and every applied value.
    #[test]
    fn mode_table() {
        use PowerProfile::{Balanced, Performance, PowerSaver};
        let cool = || FanSetting::Preset { preset: "cool".into() };
        let auto = || FanSetting::Auto;
        #[rustfmt::skip]
        let table = [
            ("library", "Fısıltı", "kütüphane ve gece", "daily", false, 1800, 1200, FanSetting::Preset { preset: "quiet".into() }, PowerSaver, Epp::Power),
            ("quiet", "Sessiz", "ofis ve ders", "daily", false, 1800, 1200, auto(), PowerSaver, Epp::Power),
            ("balanced_cool", "Dengeli", "ekran kartı 1.800 MHz", "daily", false, 2400, 1800, auto(), Balanced, Epp::BalancePerformance),
            ("daily_cool", "Günlük", "ekran kartı serbest", "daily", false, 2400, 0, auto(), Balanced, Epp::BalancePerformance),
            ("gaming_cool", "Serin", "ekran kartı 2.250 MHz", "game", false, 0, 2250, cool(), Balanced, Epp::BalancePerformance),
            ("smooth", "Akıcı", "ekran kartı serbest", "game", false, 2400, 0, cool(), Balanced, Epp::BalancePerformance),
            ("sweet_spot", "Güçlü", "ekran kartı 2.475 MHz", "game", true, 4900, 2475, cool(), Balanced, Epp::BalancePerformance),
            ("turbo", "Turbo", "sınırsız, fanlar tam hızda", "game", true, 0, 0, FanSetting::Boost, Performance, Epp::Performance),
        ];
        assert_eq!(THERMAL_PRESETS.len(), table.len());
        for (p, (key, name, short, group, boost, cpu, gpu, fan, power, epp)) in THERMAL_PRESETS.iter().zip(table) {
            assert_eq!((p.key, p.name, p.short, p.group), (key, name, short, group));
            let s = thermal_preset(key).unwrap();
            assert_eq!((s.boost_enabled, s.cpu_max_mhz, s.gpu_max_mhz), (Some(boost), Some(cpu), Some(gpu)), "{key}");
            assert_eq!((s.fan, s.power_profile, s.cpu_epp), (Some(fan), Some(power), Some(epp)), "{key}");
        }
    }

    #[test]
    fn stock_stays_usable_but_unlisted() {
        assert!(THERMAL_PRESETS.iter().all(|p| p.key != "stock"));
        let s = thermal_preset("stock").unwrap();
        s.validate().unwrap();
        assert!(s.fan.is_none());
    }
}

//! `r9tctl load-test <target|fan> <saniye> <çıktı.json>` (Faz 3 load tests): full CPU
//! load on every core while r9td holds either a temperature target (75/72 °C) or the
//! `cool` fan preset; samples every 2 s and writes the rows as JSON. Needs control mode.
//! Afterwards — also on Ctrl-C and errors — the target is stopped and the settings
//! read at the start (`policy` → `last`) are applied again; without them it does not start.

use std::process::ExitCode;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::sweep::{trap_signals, STOP};

fn burn(until: Instant) {
    let mut x = 1u32;
    while Instant::now() < until && !STOP.load(Ordering::Relaxed) {
        for _ in 0..10_000 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        }
        std::hint::black_box(x);
    }
}

/// What `stock` changes and therefore must be known beforehand.
const NEEDED: [&str; 4] = ["power_profile", "boost_enabled", "cpu_max_mhz", "gpu_max_mhz"];

/// The settings to go back to, from the `policy` reply. Keyboard colours are left
/// out: the test does not touch them and re-applying would stop a running effect.
fn start_state(policy: &Value) -> Result<Value, String> {
    let mut last = policy["last"].as_object().cloned().ok_or("r9td'de kayıtlı ayar yok")?;
    if NEEDED.iter().any(|k| last.get(*k).is_none_or(Value::is_null)) {
        return Err("kayıtlı ayarlar eksik".into());
    }
    for k in ["rgb", "rgb_map", "brightness"] {
        last.remove(k);
    }
    Ok(Value::Object(last))
}

/// Puts the start settings back. If that fails the fans are left on EC auto.
fn restore(settings: &Value, target: bool, mut call: impl FnMut(&str, Value) -> Result<Value, String>) -> Result<(), String> {
    if target {
        if let Err(e) = call("temperature_target_stop", json!({})) {
            eprintln!("sıcaklık hedefi kapatılamadı: {e}");
        }
    }
    // Saved settings without a fan entry keep the fans on auto.
    let auto = call("auto", json!({}));
    match call("profile", json!({"settings": settings})) {
        Ok(_) => match auto {
            Err(e) if settings["fan"].is_null() => Err(format!("fanlar otomatiğe alınamadı: {e}")),
            _ => Ok(()),
        },
        Err(e) => Err(match call("auto", json!({})) {
            Ok(_) => format!("eski ayarlar geri yüklenemedi: {e}. Fanlar EC otomatiğinde; modunuzu yeniden seçin."),
            Err(a) => format!("eski ayarlar geri yüklenemedi: {e}; fanlar otomatiğe de alınamadı: {a}"),
        }),
    }
}

fn sample(c: &mut crate::client::Client) -> Value {
    let s = crate::rpc(c, "status", json!({})).unwrap_or(Value::Null);
    let v = |p: &[&str]| p.iter().fold(&s, |d, k| &d[*k])["value"].clone();
    let max_freq = std::fs::read_to_string("/sys/devices/system/cpu/cpufreq/policy0/scaling_max_freq")
        .ok()
        .and_then(|t| t.trim().parse::<u64>().ok())
        .map(|k| k / 1000);
    json!({
        "cpu": v(&["cpu", "ec_temp_c"]), "gpu": v(&["gpu", "ec_temp_c"]),
        "duty": v(&["fans", "cpu_duty_pct"]), "rpm": v(&["fans", "cpu_rpm"]),
        "maxf": max_freq, "freq": v(&["cpu", "freq_mhz"]), "pkg": v(&["cpu", "package_w"]),
        "mode": v(&["fans", "mode"]), "guard": s["authority"]["guard_active"],
    })
}

pub fn run(args: &[String]) -> ExitCode {
    let (Some(mode), Some(secs), Some(out)) = (args.first(), args.get(1).and_then(|s| s.parse::<u64>().ok()), args.get(2)) else {
        eprintln!("Kullanım: r9tctl load-test <target|fan> <saniye> <çıktı.json>");
        return ExitCode::from(2);
    };
    let target = match mode.as_str() {
        "target" => true,
        "fan" => false,
        _ => {
            eprintln!("mod target ya da fan olmalı");
            return ExitCode::from(2);
        }
    };
    let mut c = match crate::connect() {
        Ok(c) => c,
        Err(code) => return code,
    };
    let settings = match crate::rpc(&mut c, "policy", json!({})).and_then(|p| start_state(&p)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("başlangıç ayarları okunamadı ({e}); test başlatılmadı. Önce bir soğutma modu seçin.");
            return ExitCode::FAILURE;
        }
    };
    let say = |r: Result<Value, String>| match r {
        Ok(v) => println!("{}", v["message"].as_str().unwrap_or("")),
        Err(e) => println!("hata: {e}"),
    };
    trap_signals();
    // "stock" is not a listed mode; it stays as the no-limits starting point of this test.
    let prepared = crate::rpc(&mut c, "thermal_preset", json!({"preset": "stock"})).and_then(|v| {
        say(Ok(v));
        if target {
            crate::rpc(&mut c, "temperature_target", json!({"cpu": 75, "gpu": 72}))
        } else {
            crate::rpc(&mut c, "fan_preset", json!({"preset": "cool"}))
        }
    });
    let ready = prepared.is_ok();
    say(prepared);
    let mut rows = Vec::new();
    if ready {
        std::thread::sleep(Duration::from_secs(3));
        let t0 = Instant::now();
        let stop = t0 + Duration::from_secs(secs);
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        let workers: Vec<_> = (0..cores).map(|_| std::thread::spawn(move || burn(stop))).collect();
        while Instant::now() < stop && !STOP.load(Ordering::Relaxed) {
            let mut r = sample(&mut c);
            let t = t0.elapsed().as_secs();
            r["t"] = json!(t);
            if t % 10 == 0 || r["guard"] == true {
                println!("{r}");
            }
            rows.push(r);
            std::thread::sleep(Duration::from_secs(2));
        }
        for w in workers {
            let _ = w.join();
        }
        if !STOP.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(4));
            println!("yük sonrası {}", sample(&mut c));
        }
    }
    // Test sırasında bağlantı kopmuş olabilir: geri yükleme yeni bağlantıyla.
    let restored = match crate::connect() {
        Ok(mut c) => restore(&settings, target, |m, p| crate::rpc(&mut c, m, p)),
        Err(_) => Err("r9td'ye bağlanılamadı; eski ayarlar geri yüklenemedi (r9td yoklama kesilince fanları otomatiğe alır)".into()),
    };
    match &restored {
        Ok(()) => println!("eski ayarlar geri yüklendi"),
        Err(e) => eprintln!("{e}"),
    }
    if let Err(e) = std::fs::write(out, serde_json::to_string(&rows).unwrap_or_default()) {
        eprintln!("{out}: {e}");
        return ExitCode::FAILURE;
    }
    if ready && restored.is_ok() && !STOP.load(Ordering::Relaxed) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn last() -> Value {
        json!({"power_profile": "balanced", "boost_enabled": false, "cpu_max_mhz": 3500, "gpu_max_mhz": 0, "rgb": [1, 2, 3], "brightness": 20})
    }

    #[test]
    fn refuses_without_a_readable_start_state() {
        assert!(start_state(&json!({"last": null})).is_err());
        assert!(start_state(&json!({"last": {"fan": {"mode": "auto"}}})).is_err());
        let s = start_state(&json!({"last": last()})).unwrap();
        assert!(s.get("rgb").is_none() && s.get("brightness").is_none());
        assert_eq!(s["cpu_max_mhz"], 3500);
    }

    #[test]
    fn restore_applies_saved_settings_or_leaves_fans_auto() {
        let settings = start_state(&json!({"last": last()})).unwrap();
        let mut calls = Vec::new();
        restore(&settings, true, |m, _| {
            calls.push(m.to_owned());
            Ok(Value::Null)
        })
        .unwrap();
        assert_eq!(calls, ["temperature_target_stop", "auto", "profile"]);
        calls.clear();
        let e = restore(&settings, false, |m, _| {
            calls.push(m.to_owned());
            if m == "profile" { Err("meşgul".into()) } else { Ok(Value::Null) }
        })
        .unwrap_err();
        assert!(e.contains("EC otomatiğinde"));
        assert_eq!(calls, ["auto", "profile", "auto"]);
    }
}

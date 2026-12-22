//! Read-only local diagnostics that need no service: process CPU/RSS sampler and
//! s2idle snapshots (port of legacy `processes.py` / `sleepdiag.py`). Nothing here
//! writes to sysfs; only the sleep baseline and exports go to the user's home.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

fn read(p: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_owned())
}

fn num(p: impl AsRef<Path>) -> Option<i64> {
    read(p)?.parse().ok()
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/tmp".into())
}

/// `(comm, utime+stime, starttime)` from `/proc/<pid>/stat`.
fn parse_stat(text: &str) -> Option<(String, u64, u64)> {
    let l = text.find('(')?;
    let r = text.rfind(')')?;
    let comm = text.get(l + 1..r)?.to_owned();
    let f: Vec<&str> = text.get(r + 2..)?.split_whitespace().collect();
    Some((comm, f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?, f.get(19)?.parse().ok()?))
}

/// pid → (start time, CPU ticks) at the previous sample.
type Ticks = HashMap<u32, (u64, u64)>;

/// `root` and every process below it, from `(pid, parent)` pairs.
fn descendants(root: u32, parents: &[(u32, u32)]) -> Vec<u32> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        let parent = out[i];
        for &(pid, ppid) in parents {
            if ppid == parent && !out.contains(&pid) {
                out.push(pid);
            }
        }
        i += 1;
    }
    out
}

/// This process and its children (WebKit's web and network processes).
pub fn own_pids() -> Vec<u32> {
    let parents: Vec<(u32, u32)> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let pid = e.file_name().to_str()?.parse().ok()?;
            let stat = read(e.path().join("stat"))?;
            let ppid = stat.get(stat.rfind(')')? + 2..)?.split_whitespace().nth(1)?.parse().ok()?;
            Some((pid, ppid))
        })
        .collect();
    descendants(std::process::id(), &parents)
}

#[derive(Default)]
pub struct ProcSampler {
    last: Option<(Instant, Ticks)>,
}

impl ProcSampler {
    /// Top `limit` processes by CPU % since the previous call. The first call takes
    /// a 300 ms baseline so the table never opens with every process at 0 %.
    pub fn sample(&mut self, limit: usize) -> Value {
        if self.last.is_none() {
            self.sample_once(0);
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        self.sample_once(limit)
    }

    fn sample_once(&mut self, limit: usize) -> Value {
        let now = Instant::now();
        let page = 4096u64;
        let tck = 100.0f64;
        let mut ticks = HashMap::new();
        let mut rows = Vec::new();
        let mut unreadable = 0u32;
        if let Ok(rd) = std::fs::read_dir("/proc") {
            for e in rd.flatten() {
                let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
                let Some((comm, t, start)) = read(e.path().join("stat")).as_deref().and_then(parse_stat) else {
                    unreadable += 1;
                    continue;
                };
                let rss = read(e.path().join("statm"))
                    .and_then(|s| s.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()))
                    .map(|p| p * page);
                ticks.insert(pid, (start, t));
                rows.push((pid, comm, t, start, rss));
            }
        }
        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
        let mut out: Vec<Value> = rows
            .into_iter()
            .map(|(pid, comm, t, start, rss)| {
                let pct = match &self.last {
                    Some((then, prev)) => match prev.get(&pid) {
                        Some((s, pt)) if *s == start && t >= *pt => {
                            let dt = now.duration_since(*then).as_secs_f64().max(1e-3);
                            (t - pt) as f64 / tck / dt * 100.0
                        }
                        _ => 0.0,
                    },
                    None => 0.0,
                };
                json!({"pid": pid, "name": comm, "cpu_pct": pct, "cpu_share_pct": pct / cpus, "rss": rss, "start_time": start})
            })
            .collect();
        out.sort_by(|a, b| {
            let k = |v: &Value| (v["cpu_pct"].as_f64().unwrap_or(0.0), v["rss"].as_u64().unwrap_or(0));
            k(b).partial_cmp(&k(a)).unwrap_or(std::cmp::Ordering::Equal)
        });
        let total = out.len();
        out.truncate(limit);
        self.last = Some((now, ticks));
        json!({"processes": out, "total": total, "unreadable": unreadable, "cpus": cpus})
    }
}

/// Battery, AC and suspend counters (incl. AMD hardware-sleep residency).
pub fn sleep_snapshot() -> Value {
    let ps = Path::new("/sys/class/power_supply");
    let (mut ac, mut bat) = (None::<bool>, Value::Null);
    if let Ok(rd) = std::fs::read_dir(ps) {
        let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            match read(p.join("type")).as_deref() {
                Some("Mains") | Some("USB") => {
                    if let Some(o) = num(p.join("online")) {
                        ac = Some(ac.unwrap_or(false) || o != 0);
                    }
                }
                Some("Battery") if bat.is_null() => {
                    let volt = num(p.join("voltage_now"));
                    // Same as r9t-hal power.rs: charge × voltage_min_design (stable across load).
                    let v_design = num(p.join("voltage_min_design")).or(volt);
                    let energy = num(p.join("energy_now"))
                        .or_else(|| Some(num(p.join("charge_now"))? * v_design? / 1_000_000));
                    let power = num(p.join("power_now"))
                        .or_else(|| Some(num(p.join("current_now"))?.abs() * volt? / 1_000_000));
                    bat = json!({
                        "name": p.file_name().map(|n| n.to_string_lossy().into_owned()),
                        "status": read(p.join("status")),
                        "capacity": num(p.join("capacity")),
                        "energy_uwh": energy,
                        "power_uw": power,
                    });
                }
                _ => {}
            }
        }
    }
    let st = Path::new("/sys/power/suspend_stats");
    // max_hw_sleep is u64::MAX on this firmware: keep it as text.
    let hw = |n: &str| read(st.join(n)).and_then(|s| s.parse::<u64>().ok()).filter(|v| *v != u64::MAX);
    json!({
        "time": SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0),
        "ac_online": ac,
        "battery": bat,
        "stats": {
            "success": num(st.join("success")),
            "fail": num(st.join("fail")),
            "last_failed_dev": read(st.join("last_failed_dev")).filter(|s| !s.is_empty()),
            "last_failed_errno": read(st.join("last_failed_errno")).filter(|s| !s.is_empty() && s != "0"),
            "last_failed_step": read(st.join("last_failed_step")).filter(|s| !s.is_empty()),
            "last_hw_sleep_us": hw("last_hw_sleep"),
            "total_hw_sleep_us": hw("total_hw_sleep"),
        },
        "mem_sleep": read("/sys/power/mem_sleep"),
        "wakeup_count": num("/sys/power/wakeup_count"),
    })
}

fn state_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/state")).join("r9t-studio")
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

pub fn sleep_baseline_save(snap: &Value) -> Result<(), String> {
    write_atomic(&state_dir().join("sleepdiag.json"), &serde_json::to_vec(snap).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

pub fn sleep_baseline_load() -> Value {
    std::fs::read(state_dir().join("sleepdiag.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

/// `XDG_DOWNLOAD_DIR` from user-dirs.dirs, else `$HOME`.
fn download_dir() -> PathBuf {
    let h = home();
    let cfg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| h.join(".config"));
    read(cfg.join("user-dirs.dirs"))
        .and_then(|t| {
            t.lines().find_map(|l| {
                let v = l.trim().strip_prefix("XDG_DOWNLOAD_DIR=")?.trim_matches('"');
                Some(PathBuf::from(v.replace("$HOME", &h.to_string_lossy())))
            })
        })
        .filter(|p| p.is_dir())
        .unwrap_or(h)
}

/// Creates `<stem>.<ext>` in `dir`, numbering it instead of replacing a file.
fn write_new(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    for n in 1..1000 {
        let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem}-{n}.{ext}") };
        let path = dir.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                f.write_all(bytes)?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// Writes `content` to the download directory; the name is reduced to a safe stem.
pub fn export_file(name: &str, content: &str) -> Result<String, String> {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "json"));
    let safe: String = stem.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).take(64).collect();
    let ext = if matches!(ext, "json" | "csv") { ext } else { "json" };
    let stem = if safe.is_empty() { "r9t" } else { &safe };
    let path = write_new(&download_dir(), stem, ext, content.as_bytes()).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

const CHANNELS: usize = 126;
const COLS: usize = 21;
const KEY_ID_MAX: usize = 24;
/// A full document is about 12 KiB.
const KEYMAP_FILE_MAX: u64 = 64 * 1024;

fn keymap_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".config"))
        .join("r9t-studio/keymap-tr-q.json")
}

fn check_keys(keys: &[Option<String>]) -> Result<(), String> {
    if keys.len() != CHANNELS {
        return Err(format!("{} tuş, {CHANNELS} bekleniyor.", keys.len()));
    }
    let mut seen = HashSet::new();
    for id in keys.iter().flatten() {
        if id.is_empty() || id.chars().count() > KEY_ID_MAX || id.chars().any(char::is_control) {
            return Err(format!("Geçersiz tuş kimliği: 1–{KEY_ID_MAX} karakter olmalı."));
        }
        if !seen.insert(id) {
            return Err(format!("\"{id}\" tuşu iki kez atanmış."));
        }
    }
    Ok(())
}

/// Same shape as `data/keymap-tr-q.json` (written by `r9tctl keymap-calibrate`).
fn keymap_document(keys: &[Option<String>]) -> Value {
    let assigned = keys.iter().flatten().count();
    json!({
        "version": 1,
        "layout": "tr-q",
        "grid": {"rows": CHANNELS / COLS, "cols": COLS, "channel": "row*21+col"},
        "verified": assigned >= 100,
        "calibrated_count": assigned,
        "keys": keys.iter().enumerate().map(|(i, k)| json!({
            "index": i, "row": i / COLS, "col": i % COLS, "label": k, "led": k.as_ref().map(|_| true),
        })).collect::<Vec<_>>(),
    })
}

/// The user's file, rebuilt from its labels; `None` if missing or invalid in any way.
fn user_keymap(path: &Path) -> Option<Value> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > KEYMAP_FILE_MAX {
        return None;
    }
    let doc: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if doc["version"] != 1 || doc["layout"] != "tr-q" {
        return None;
    }
    let keys = doc["keys"]
        .as_array()?
        .iter()
        .enumerate()
        .map(|(i, k)| match (k["index"].as_u64() == Some(i as u64), k.get("label")?) {
            (true, Value::Null) => Some(None),
            (true, Value::String(s)) => Some(Some(s.clone())),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    check_keys(&keys).ok()?;
    Some(keymap_document(&keys))
}

fn keymap_at(path: &Path) -> Value {
    user_keymap(path).unwrap_or_else(|| serde_json::from_str(include_str!("../../../data/keymap-tr-q.json")).unwrap_or(Value::Null))
}

/// Writes a new file (never through an existing one or a symlink) and renames it over
/// the target, which replaces a symlink itself instead of what it points to.
fn save_keymap_at(path: &Path, keys: &[Option<String>]) -> Result<Value, String> {
    check_keys(keys)?;
    let doc = keymap_document(keys);
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let result = (|| {
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
            f.write_all(&serde_json::to_vec_pretty(&doc)?)?;
            f.write_all(b"\n")?;
            f.sync_all()?;
            std::fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    };
    write().map_err(|e| format!("Tuş haritası kaydedilemedi: {e}"))?;
    Ok(doc)
}

fn reset_keymap_at(path: &Path) -> Result<Value, String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Tuş haritası silinemedi: {e}")),
        _ => Ok(keymap_at(path)),
    }
}

pub fn keymap() -> Value {
    keymap_at(&keymap_path())
}

pub fn save_keymap(keys: &[Option<String>]) -> Result<Value, String> {
    save_keymap_at(&keymap_path(), keys)
}

pub fn reset_keymap() -> Result<Value, String> {
    reset_keymap_at(&keymap_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_with_spaces_in_comm() {
        let t = "1234 (Web Content) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 999 20";
        assert_eq!(parse_stat(t), Some(("Web Content".into(), 11 + 12, 999)));
        assert_eq!(parse_stat("garbage"), None);
    }

    #[test]
    fn own_processes_include_children_and_grandchildren() {
        let parents = [(10, 1), (11, 10), (12, 11), (20, 1), (13, 10)];
        assert_eq!(descendants(10, &parents), vec![10, 11, 13, 12]);
        let mut child = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        let mine = own_pids();
        let _ = child.kill();
        let _ = child.wait();
        assert!(mine.contains(&std::process::id()) && mine.contains(&child.id()) && !mine.contains(&1));
    }

    #[test]
    fn export_never_replaces_a_file() {
        let d = Dir::new("export");
        let a = write_new(&d.0, "r9t-kiyas", "csv", b"a").unwrap();
        let b = write_new(&d.0, "r9t-kiyas", "csv", b"b").unwrap();
        assert_eq!(b, d.0.join("r9t-kiyas-2.csv"));
        assert_eq!(std::fs::read(a).unwrap(), b"a");
    }

    #[test]
    fn sampler_reports_self() {
        let mut s = ProcSampler::default();
        let v = s.sample(5000);
        let me = std::process::id();
        assert!(v["processes"].as_array().unwrap().iter().any(|p| p["pid"] == me));
        // First call already carries a baseline: this busy thread shows up with CPU > 0.
        let mut fresh = ProcSampler::default();
        let spin = std::thread::spawn(|| {
            let t = Instant::now();
            while t.elapsed() < std::time::Duration::from_millis(600) {
                std::hint::black_box(0u64);
            }
        });
        let v = fresh.sample(5000);
        spin.join().unwrap();
        let mine = v["processes"].as_array().unwrap().iter().find(|p| p["pid"] == me).unwrap();
        assert!(mine["cpu_pct"].as_f64().unwrap() > 0.0, "{mine}");
    }

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("r9t-keymap-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }

        fn file(&self) -> PathBuf {
            self.0.join("r9t-studio/keymap-tr-q.json")
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn keys(n: usize) -> Vec<Option<String>> {
        (0..126).map(|i| (i < n).then(|| format!("k{i}"))).collect()
    }

    #[test]
    fn keymap_has_126_keys() {
        let d = Dir::new("embedded");
        assert_eq!(keymap_at(&d.file())["keys"].as_array().map(Vec::len), Some(126));
    }

    #[test]
    fn keymap_saves_loads_and_resets() {
        use std::os::unix::fs::PermissionsExt;
        let d = Dir::new("roundtrip");
        let embedded = keymap_at(&d.file());
        let saved = save_keymap_at(&d.file(), &keys(99)).unwrap();
        assert_eq!((saved["verified"].clone(), saved["calibrated_count"].clone()), (json!(false), json!(99)));
        let saved = save_keymap_at(&d.file(), &keys(100)).unwrap();
        assert_eq!(saved["verified"], true);
        assert_eq!(saved["keys"][22], json!({"index": 22, "row": 1, "col": 1, "label": "k22", "led": true}));
        assert_eq!(keymap_at(&d.file()), saved);
        assert_eq!(std::fs::metadata(d.file()).unwrap().permissions().mode() & 0o177, 0);
        assert_eq!(std::fs::read_dir(d.file().parent().unwrap()).unwrap().count(), 1, "geçici dosya kalmaz");
        assert_eq!(reset_keymap_at(&d.file()).unwrap(), embedded);
        assert!(!d.file().exists());
        reset_keymap_at(&d.file()).unwrap();
    }

    #[test]
    fn keymap_rejects_bad_input_and_bad_files() {
        let d = Dir::new("invalid");
        let with = |id: &str| {
            let mut k = keys(2);
            k[1] = Some(id.into());
            k
        };
        for bad in [keys(1)[..125].to_vec(), with("k0"), with(""), with("a\nb"), with(&"x".repeat(25))] {
            assert!(save_keymap_at(&d.file(), &bad).is_err(), "{bad:?}");
        }
        assert!(!d.file().exists());
        save_keymap_at(&d.file(), &with(&"ş".repeat(24))).unwrap();
        let embedded = keymap_at(&d.0.join("none"));
        for bad in ["not json", "{}", r#"{"version":1,"layout":"tr-q","keys":[]}"#] {
            std::fs::write(d.file(), bad).unwrap();
            assert_eq!(keymap_at(&d.file()), embedded, "{bad}");
        }
    }

    #[test]
    fn keymap_save_replaces_a_symlink_without_touching_its_target() {
        let d = Dir::new("symlink");
        let victim = d.0.join("victim");
        std::fs::write(&victim, "keep").unwrap();
        std::fs::create_dir_all(d.file().parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&victim, d.file()).unwrap();
        save_keymap_at(&d.file(), &keys(3)).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        assert!(std::fs::symlink_metadata(d.file()).unwrap().is_file());
    }
}

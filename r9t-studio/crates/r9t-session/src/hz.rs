//! Low refresh rate on battery (only eDP, only modes the compositor lists). The rate
//! to return to is kept in `hz.json`, so it survives a restart of the agent, a failed
//! mode change and a panel that is off when AC returns.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use r9t_protocol::session::OutputState;

use crate::Agent;

/// Output name → rate to restore.
pub type Saved = BTreeMap<String, u32>;

#[derive(Debug, Default)]
pub struct HzState {
    pub saved: Saved,
    last_ac: Option<bool>,
    /// Unplugged, but the panel has not been lowered yet.
    lower: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    Lower { output: String, hz: u32 },
    Restore { output: String, hz: u32 },
}

impl HzState {
    pub fn new(saved: Saved) -> Self {
        Self { saved, ..Default::default() }
    }

    /// The user chose a rate: nothing left to restore or lower. True when `saved` changed.
    pub fn user_picked(&mut self, output: &str) -> bool {
        self.lower = false;
        self.saved.remove(output).is_some()
    }

    /// What to change now. `outputs` is only asked for when something may be due.
    pub fn plan(&mut self, enabled: bool, watch: bool, ac: Option<bool>, outputs: impl FnOnce() -> Option<Vec<OutputState>>) -> Vec<Act> {
        if watch {
            // power-watch.sh owns the rate now; an old value must not come back later.
            *self = Self::default();
            return Vec::new();
        }
        if !enabled {
            (self.last_ac, self.lower) = (None, false);
        } else {
            let Some(ac) = ac else { return Vec::new() };
            if self.last_ac != Some(ac) {
                (self.last_ac, self.lower) = (Some(ac), !ac);
            }
        }
        let restore = !enabled || ac == Some(true);
        if !(restore && !self.saved.is_empty() || !restore && self.lower) {
            return Vec::new();
        }
        let Some(list) = outputs() else { return Vec::new() };
        let mut acts = Vec::new();
        if restore {
            self.saved.retain(|name, hz| {
                let Some(o) = list.iter().find(|o| &o.name == name) else { return true };
                if (o.refresh_hz - *hz as f32).abs() < 1.0 {
                    return false;
                }
                acts.push(Act::Restore { output: name.clone(), hz: *hz });
                true
            });
            return acts;
        }
        let mut panel = false;
        for o in list.iter().filter(|o| o.name.starts_with("eDP")) {
            panel = true;
            let low = o.available_hz.iter().copied().fold(f32::MAX, f32::min);
            if low < o.refresh_hz - 1.0 {
                self.saved.insert(o.name.clone(), o.refresh_hz.round() as u32);
                acts.push(Act::Lower { output: o.name.clone(), hz: low.round() as u32 });
            }
        }
        // No panel listed (off): try again later.
        self.lower = !panel || !acts.is_empty();
        acts
    }

    /// A planned change succeeded; a failed one stays and is planned again.
    pub fn done(&mut self, act: &Act) {
        match act {
            Act::Lower { .. } => self.lower = false,
            Act::Restore { output, .. } => {
                self.saved.remove(output);
            }
        }
    }
}

pub fn path() -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state"));
    base.join("r9t-studio/hz.json")
}

pub fn load(path: &Path) -> Saved {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Atomic: temporary file, then rename.
pub fn save(path: &Path, saved: &Saved) {
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(saved)?)?;
        std::fs::rename(&tmp, path)
    };
    if let Err(e) = write() {
        eprintln!("r9t-session: {} yazılamadı: {e}", path.display());
    }
}

/// Scanning every `/proc/*/cmdline` is costly; reuse the answer for this long.
const WATCH_TTL: Duration = Duration::from_secs(30);

#[derive(Default)]
struct WatchCache {
    last: Option<(Instant, Option<bool>, bool)>,
}

impl WatchCache {
    /// Looks again after `WATCH_TTL` or when the power source changed.
    fn get(&mut self, now: Instant, ac: Option<bool>, scan: impl FnOnce() -> bool) -> bool {
        match self.last {
            Some((at, seen, running)) if seen == ac && now.duration_since(at) < WATCH_TTL => running,
            _ => {
                let running = scan();
                self.last = Some((now, ac, running));
                running
            }
        }
    }
}

/// One tick (blocking). Returns the status text and the error, if any.
fn tick(agent: &Agent, watch_cache: &mut WatchCache) -> (&'static str, Option<String>) {
    let enabled = agent.config.lock().unwrap_or_else(|p| p.into_inner()).low_hz_on_battery;
    let mut state = agent.hz.lock().unwrap_or_else(|p| p.into_inner());
    let ac = crate::on_ac();
    let watch = (enabled || !state.saved.is_empty()) && watch_cache.get(Instant::now(), ac, crate::power_watch_running);
    let text = match (enabled, watch) {
        (false, _) => "kapalı",
        (true, true) => "power-watch.sh çalışıyor; Hz'e dokunulmuyor",
        (true, false) => "pilde en düşük Hz",
    };
    let d = agent.desktop;
    let before = state.saved.clone();
    let mut error = None;
    let acts = state.plan(enabled, watch, ac, || crate::outputs(d).map_err(|e| error = Some(e)).ok());
    // Written before the change: the old rate is safe even if the agent dies now.
    if state.saved != before {
        save(&path(), &state.saved);
    }
    let planned = state.saved.clone();
    for act in &acts {
        let (Act::Lower { output, hz } | Act::Restore { output, hz }) = act;
        match crate::set_refresh(d, output, *hz) {
            Ok(_) => state.done(act),
            Err(e) => error = Some(e),
        }
    }
    if state.saved != planned {
        save(&path(), &state.saved);
    }
    (text, error)
}

pub async fn policy(agent: Arc<Agent>) {
    let mut cache = WatchCache::default();
    // Aynı hata her 2 sn'de bir günlüğe yazılmasın.
    let mut logged: Option<String> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let a = agent.clone();
        let result = tokio::task::spawn_blocking(move || {
            let r = tick(&a, &mut cache);
            (r, cache)
        })
        .await;
        let ((text, error), c) = match result {
            Ok(r) => r,
            Err(e) => {
                eprintln!("r9t-session: {e}");
                cache = WatchCache::default();
                continue;
            }
        };
        cache = c;
        *agent.hz_policy.lock().unwrap_or_else(|p| p.into_inner()) = text.into();
        if let Some(e) = error.as_ref().filter(|e| Some(*e) != logged.as_ref()) {
            eprintln!("r9t-session: Hz politikası: {e}");
        }
        logged = error;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(hz: f32) -> Option<Vec<OutputState>> {
        Some(vec![OutputState { name: "eDP-1".into(), width: 2560, height: 1600, refresh_hz: hz, available_hz: vec![60.0, 240.0, 300.0] }])
    }

    fn lower(hz: u32) -> Act {
        Act::Lower { output: "eDP-1".into(), hz }
    }

    fn restore(hz: u32) -> Act {
        Act::Restore { output: "eDP-1".into(), hz }
    }

    fn saved(hz: u32) -> Saved {
        Saved::from([("eDP-1".to_owned(), hz)])
    }

    /// Unplugged at 240 Hz and lowered successfully.
    fn on_battery() -> HzState {
        let mut s = HzState::default();
        let acts = s.plan(true, false, Some(false), || panel(240.0));
        assert_eq!(acts, vec![lower(60)]);
        s.done(&acts[0]);
        s
    }

    #[test]
    fn lowers_once_and_restores_after_success_only() {
        let mut s = on_battery();
        assert_eq!(s.saved, saved(240));
        assert!(s.plan(true, false, Some(false), || panic!("nothing due")).is_empty());
        // failed restore: planned again, entry kept
        for _ in 0..2 {
            assert_eq!(s.plan(true, false, Some(true), || panel(60.0)), vec![restore(240)]);
            assert_eq!(s.saved, saved(240));
        }
        s.done(&restore(240));
        assert!(s.saved.is_empty());
        assert!(s.plan(true, false, Some(true), || panic!("nothing due")).is_empty());
    }

    #[test]
    fn panel_off_keeps_the_rate_and_the_pending_lowering() {
        let mut s = on_battery();
        assert!(s.plan(true, false, Some(true), || Some(Vec::new())).is_empty());
        assert_eq!(s.saved, saved(240));
        assert_eq!(s.plan(true, false, Some(true), || panel(60.0)), vec![restore(240)]);
        let mut s = HzState::default();
        assert!(s.plan(true, false, Some(false), || Some(Vec::new())).is_empty());
        assert_eq!(s.plan(true, false, Some(false), || panel(300.0)), vec![lower(60)]);
        // failed lowering is retried, the rate to return to stays
        assert_eq!(s.plan(true, false, Some(false), || panel(300.0)), vec![lower(60)]);
        assert_eq!(s.saved, saved(300));
    }

    #[test]
    fn a_rate_picked_by_the_user_wins() {
        let mut s = on_battery();
        assert!(s.user_picked("eDP-1"));
        assert!(s.plan(true, false, Some(false), || panel(300.0)).is_empty());
        assert!(s.plan(true, false, Some(true), || panel(300.0)).is_empty());
    }

    #[test]
    fn saved_rate_survives_a_restart_on_battery() {
        let mut s = HzState { saved: saved(240), ..Default::default() };
        assert!(s.plan(true, false, Some(false), || panel(60.0)).is_empty());
        assert_eq!(s.plan(true, false, Some(true), || panel(60.0)), vec![restore(240)]);
    }

    #[test]
    fn option_off_restores_once_and_power_watch_touches_nothing() {
        let mut s = on_battery();
        assert_eq!(s.plan(false, false, Some(false), || panel(60.0)), vec![restore(240)]);
        s.done(&restore(240));
        assert!(s.plan(false, false, Some(false), || panic!("nothing due")).is_empty());
        let mut s = on_battery();
        assert!(s.plan(true, true, Some(true), || panic!("must not touch")).is_empty());
        assert!(s.saved.is_empty());
    }

    #[test]
    fn saved_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("r9t-studio/hz.json");
        assert!(load(&file).is_empty());
        save(&file, &saved(240));
        assert_eq!(load(&file), saved(240));
        assert!(!file.with_extension("tmp").exists());
    }

    #[test]
    fn power_watch_answer_is_cached() {
        let mut c = WatchCache::default();
        let t = Instant::now();
        assert!(c.get(t, Some(true), || true));
        assert!(c.get(t + Duration::from_secs(29), Some(true), || panic!("cached")));
        assert!(!c.get(t + Duration::from_secs(29), Some(false), || false), "AC changed");
        assert!(c.get(t + Duration::from_secs(61), Some(false), || true), "expired");
    }
}

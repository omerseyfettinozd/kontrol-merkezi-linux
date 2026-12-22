//! Putting settings back: the start-up restore, retries of failed automation applies,
//! the automation snapshot and leaving Turbo on battery.

use super::*;

/// Settings from before an app rule; kept until they are restored or obsolete.
pub(super) const SNAPSHOT: &str = "automation-snapshot.json";
/// Retries wait 2, 4, 8, 16, 32, then 60 s: about a quarter of an hour in total.
const RETRY_ATTEMPTS: u8 = 20;
const RETRY_MAX_DELAY_S: u64 = 60;
/// AC must be gone this long before Turbo is left.
const BATTERY_DEBOUNCE: Duration = Duration::from_secs(2);
/// A configured battery rule gets this long to apply (its own debounce is 3 s).
const BATTERY_RULE_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy)]
pub(super) struct Backoff {
    at: Instant,
    attempt: u8,
}

impl Backoff {
    fn first(now: Instant) -> Self {
        Self { at: now + Duration::from_secs(2), attempt: 1 }
    }

    #[cfg(test)]
    pub(super) fn due(now: Instant) -> Self {
        Self { at: now, attempt: 1 }
    }

    fn next(self, now: Instant) -> Option<Self> {
        let delay = (2u64 << self.attempt.min(6)).min(RETRY_MAX_DELAY_S);
        (self.attempt < RETRY_ATTEMPTS).then(|| Self { at: now + Duration::from_secs(delay), attempt: self.attempt + 1 })
    }
}

enum AutoJob {
    /// `startup` rules act once, so they are not dropped when they stop being "active".
    Apply { name: String, settings: Box<ProfileSettings>, startup: bool },
    Restore,
}

pub(super) struct AutoRetry {
    job: AutoJob,
    reason: String,
    when: Backoff,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Snapshot {
    settings: ProfileSettings,
    effect: Option<RgbEffect>,
    /// An app rule changed the keyboard light, so it is put back too.
    restore_rgb: bool,
}

fn daily() -> ProfileSettings {
    presets::thermal_preset("daily_cool").expect("known preset")
}

/// Power, limits and fan of `s` (without the GPU) that are still waiting.
fn waiting(s: &ProfileSettings) -> bool {
    s.power_profile.is_some() || s.boost_enabled.is_some() || s.cpu_max_mhz.is_some() || s.cpu_epp.is_some() || s.fan.is_some()
}

impl Control {
    // ---------------- restore of the requested settings ----------------

    /// Reapplies the last requested settings, each on its own: one that cannot be
    /// applied yet (ppd or NVML late at boot) neither blocks nor rolls back the rest.
    pub(super) fn restore_desired(&mut self) {
        let d = self.desired.clone();
        self.restore_light(&d);
        let now = Instant::now();
        self.unrestored = ProfileSettings {
            power_profile: d.power_profile,
            boost_enabled: d.boost_enabled,
            cpu_max_mhz: d.cpu_max_mhz,
            gpu_max_mhz: d.gpu_max_mhz.filter(|m| *m != 0),
            cpu_epp: d.cpu_epp,
            fan: d.fan,
            ..Default::default()
        };
        let errors = self.restore_pass();
        if waiting(&self.unrestored) {
            self.restore_retry = Some(Backoff::first(now));
            self.note("restore", false, format!("yeniden başlatma: bazı ayarlar uygulanamadı, yeniden denenecek: {}", errors.join("; ")));
        } else {
            self.note("restore", true, "yeniden başlatma: son istenen ayarlar uygulandı");
        }
        if self.unrestored.gpu_max_mhz.is_some() {
            self.gpu_restore = Some((now, 1));
        }
        self.show_restored();
    }

    fn restore_light(&mut self, d: &ProfileSettings) {
        let frame = d.rgb.map(rgb::solid).or_else(|| d.rgb_map.clone());
        let r = match (frame, d.brightness) {
            (Some(f), Some(b)) => self.apply_rgb(f, b).map_err(|e| e.message),
            // Brightness on its own: an exit while idle may have left it at 0.
            (None, Some(b)) => match &self.rgb_hal {
                Some(hal) => hal.set_brightness(self.brightness_level(b)).map_err(|e| e.to_string()),
                None => Ok(()),
            },
            _ => Ok(()),
        };
        if let Err(e) = r {
            self.note("restore", false, format!("yeniden başlatma: klavye ışığı uygulanamadı: {e}"));
        }
    }

    fn apply_power(&mut self, s: ProfileSettings) -> Result<(), String> {
        power::apply(&self.cpu, &self.ppd, &mut self.gpu, &s).map_err(|e| e.to_string())?;
        if let Some(mhz) = s.cpu_max_mhz {
            self.expected_cpu_max = if mhz == 0 { None } else { self.cpu.snapshot_max().ok() };
        }
        Ok(())
    }

    /// One attempt at everything still waiting except the GPU; returns the failures.
    fn restore_pass(&mut self) -> Vec<String> {
        let mut errors = Vec::new();
        if let Some(p) = self.unrestored.power_profile {
            match self.apply_power(ProfileSettings { power_profile: Some(p), ..Default::default() }) {
                Ok(()) => {
                    self.unrestored.power_profile = None;
                    // ppd writes boost and EPP with the profile: put the requested ones back.
                    self.unrestored.boost_enabled = self.desired.boost_enabled;
                    self.unrestored.cpu_max_mhz = self.desired.cpu_max_mhz;
                    self.unrestored.cpu_epp = self.desired.cpu_epp;
                }
                Err(e) => errors.push(e),
            }
        }
        if let Some(b) = self.unrestored.boost_enabled {
            match self.apply_power(ProfileSettings { boost_enabled: Some(b), ..Default::default() }) {
                Ok(()) => self.unrestored.boost_enabled = None,
                Err(e) => errors.push(e),
            }
        }
        if let Some(m) = self.unrestored.cpu_max_mhz {
            match self.apply_power(ProfileSettings { cpu_max_mhz: Some(m), ..Default::default() }) {
                Ok(()) => self.unrestored.cpu_max_mhz = None,
                Err(e) => errors.push(e),
            }
        }
        if let Some(e) = self.unrestored.cpu_epp {
            match self.apply_power(ProfileSettings { cpu_epp: Some(e), ..Default::default() }) {
                Ok(()) => self.unrestored.cpu_epp = None,
                Err(e) => errors.push(e),
            }
        }
        if let Some(f) = self.unrestored.fan.clone() {
            match self.apply_fan_setting(&f) {
                Ok(()) => self.unrestored.fan = None,
                Err(e) => errors.push(e.message),
            }
        }
        errors
    }

    /// Shows the mode once nothing is waiting any more.
    fn show_restored(&mut self) {
        if self.unrestored.is_empty() {
            self.recheck_active();
        }
    }

    pub(super) fn retry_restore(&mut self, now: Instant) {
        let Some(when) = self.restore_retry else { return };
        // A temperature target owns the limits and the fan for now.
        if now < when.at || self.target_saved.is_some() {
            return;
        }
        // Newer requests may have replaced everything that was waiting.
        let errors = if waiting(&self.unrestored) { self.restore_pass() } else { Vec::new() };
        if !waiting(&self.unrestored) {
            self.restore_retry = None;
            self.note("restore", true, format!("yeniden başlatma: bekleyen ayarlar tamamlandı ({}. deneme)", when.attempt));
            self.show_restored();
        } else {
            self.restore_retry = when.next(now);
            if self.restore_retry.is_none() {
                self.note("restore", false, format!("yeniden başlatma: bazı ayarlar uygulanamadı: {}", errors.join("; ")));
            }
        }
    }

    pub(super) fn retry_gpu_restore(&mut self, now: Instant) {
        let Some((at, attempt)) = self.gpu_restore else { return };
        if now < at {
            return;
        }
        // Cleared by a newer request.
        let Some(mhz) = self.unrestored.gpu_max_mhz else {
            self.gpu_restore = None;
            return;
        };
        // A temperature target owns the ceiling for now.
        if self.target_saved.is_some() {
            return;
        }
        match self.gpu.set(mhz) {
            Ok(()) => {
                self.gpu_restore = None;
                self.unrestored.gpu_max_mhz = None;
                self.note("restore", true, format!("yeniden başlatma: GPU tavanı {mhz} MHz uygulandı ({attempt}. deneme)"));
                self.show_restored();
            }
            Err(e) if attempt >= GPU_RESTORE_ATTEMPTS => {
                self.gpu_restore = None;
                self.note("restore", false, format!("yeniden başlatma: GPU tavanı uygulanamadı: {e}"));
            }
            Err(_) => self.gpu_restore = Some((now + GPU_RESTORE_RETRY, attempt + 1)),
        }
    }

    // ---------------- automation ----------------

    pub(super) fn game_reported(&mut self) {
        // The first report of a new session replaces what the old one had said.
        if self.session_lost.take().is_some() {
            self.classes.clear();
        }
        self.session_reported = true;
        // Executable rules are matched against a new scan.
        self.last_exe_scan = None;
    }

    pub(super) fn run_automation(&mut self, now: Instant) {
        if self.automation.paused {
            return;
        }
        if self.last_exe_scan.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(2)) {
            self.last_exe_scan = Some(now);
            if let Some(uid) = self.desktop_uid.or(self.session.as_ref().map(|s| s.uid)) {
                self.executables = crate::sampler::executables(uid);
            }
        }
        let source = self.power.source();
        // After a restart, wait until it is known whether the app is still running.
        if self.automation.recovering() {
            let settled = self.automation.observe(source, now);
            if now.saturating_duration_since(self.started) < RECOVERY_WAIT && !(self.session_reported && settled) {
                return;
            }
        }
        let obs = Observation { source, executables: &self.executables, classes: &self.classes };
        match self.automation.tick(&obs, now) {
            Action::None => {}
            Action::Apply { name, settings, reason, snapshot_first } => {
                self.auto_retry = None;
                if snapshot_first {
                    self.save_snapshot();
                }
                if !self.automation.holds_snapshot() {
                    self.forget_snapshot();
                } else if settings.brightness.is_some() {
                    self.mark_snapshot_rgb();
                }
                let startup = reason.starts_with("startup");
                match self.apply_profile(&settings) {
                    Ok(_) => {
                        self.active_profile = Some(name);
                        self.note("automation", true, reason);
                    }
                    Err(e) => {
                        self.note("automation", false, format!("{reason}: {}", e.message));
                        let job = AutoJob::Apply { name, settings: Box::new(settings), startup };
                        self.auto_retry = Some(AutoRetry { job, reason, when: Backoff::first(now) });
                    }
                }
            }
            Action::Restore { reason } => {
                self.auto_retry = None;
                self.active_profile = None;
                match self.restore_snapshot() {
                    Ok(()) => self.note("automation", true, reason),
                    Err(e) => {
                        self.note("automation", false, format!("{reason}: {e}"));
                        self.auto_retry = Some(AutoRetry { job: AutoJob::Restore, reason, when: Backoff::first(now) });
                    }
                }
            }
        }
    }

    pub(super) fn retry_automation(&mut self, now: Instant) {
        if self.auto_retry.as_ref().is_none_or(|r| now < r.when.at) {
            return;
        }
        // Restoring would end a temperature target the user started meanwhile.
        if self.target_saved.is_some() {
            return;
        }
        let Some(retry) = self.auto_retry.take() else { return };
        let result = match &retry.job {
            AutoJob::Apply { name, settings, startup } => {
                // The rule stopped applying, or automation was paused.
                let wanted = if *startup {
                    self.automation.doc.automation.startup.as_ref() == Some(name)
                } else {
                    self.automation.wants(name)
                };
                if self.automation.paused || !wanted {
                    return;
                }
                let (name, settings) = (name.clone(), settings.clone());
                self.apply_profile(&settings).map(|_| self.active_profile = Some(name)).map_err(|e| e.message)
            }
            AutoJob::Restore => self.restore_snapshot(),
        };
        match result {
            Ok(()) => self.note("automation", true, format!("{} ({}. yeniden deneme)", retry.reason, retry.when.attempt)),
            Err(e) => match retry.when.next(now) {
                Some(when) => self.auto_retry = Some(AutoRetry { when, ..retry }),
                None => self.note("automation", false, format!("{}: uygulanamadı, vazgeçildi: {e}", retry.reason)),
            },
        }
    }

    /// A setting the user chose wins over anything still waiting to be retried. A
    /// pending restore stays: it takes over the user's values for what was just set.
    pub(super) fn manual_change(&mut self, set: &ProfileSettings, effect: bool, target: bool) {
        let limits = set.power_profile.is_some()
            || set.boost_enabled.is_some()
            || set.cpu_max_mhz.is_some()
            || set.gpu_max_mhz.is_some()
            || set.cpu_epp.is_some()
            || set.fan.is_some();
        let mut restoring = false;
        match self.auto_retry.as_ref().map(|r| &r.job) {
            Some(AutoJob::Apply { .. }) if limits || target => self.auto_retry = None,
            Some(AutoJob::Restore) => restoring = true,
            _ => {}
        }
        if self.automation.holds_snapshot() {
            return;
        }
        if !restoring {
            // With no app rule in force, a snapshot that failed to restore is obsolete.
            self.forget_snapshot();
        } else if let Some(mut s) = self.read_snapshot() {
            merge(&mut s.settings, set);
            // ppd sets the EPP that goes with the chosen profile.
            if set.power_profile.is_some() && set.cpu_epp.is_none() {
                s.settings.cpu_epp = None;
            }
            if effect || set.rgb.is_some() || set.rgb_map.is_some() || set.brightness.is_some() {
                (s.restore_rgb, s.effect) = (false, None);
            }
            self.write_snapshot(&s);
        }
    }

    // ---------------- snapshot ----------------

    fn read_snapshot(&self) -> Option<Snapshot> {
        let bytes = std::fs::read(self.state_dir.join(SNAPSHOT)).ok()?;
        serde_json::from_slice(&bytes).ok().or_else(|| {
            // Written by an earlier version: the settings alone.
            let settings = serde_json::from_slice(&bytes).ok()?;
            Some(Snapshot { settings, effect: None, restore_rgb: false })
        })
    }

    fn write_snapshot(&self, s: &Snapshot) {
        if let Err(e) = write_atomic(&self.state_dir.join(SNAPSHOT), &serde_json::to_vec(s).unwrap_or_default()) {
            self.note("automation", false, format!("otomasyon öncesi ayarlar kaydedilemedi: {e}"));
        }
    }

    pub(super) fn forget_snapshot(&self) {
        if let Err(e) = remove_if_present(&self.state_dir.join(SNAPSHOT)) {
            self.note("automation", false, format!("eski otomasyon kaydı silinemedi: {e}"));
        }
    }

    /// An existing snapshot is from before the rules now in force: never overwritten.
    fn save_snapshot(&self) {
        if self.read_snapshot().is_none() {
            let effect = self.effect.clone().filter(|e| !matches!(e, RgbEffect::AudioReactive));
            self.write_snapshot(&Snapshot { settings: self.snapshot_settings(), effect, restore_rgb: false });
        }
    }

    fn mark_snapshot_rgb(&self) {
        if let Some(s) = self.read_snapshot().filter(|s| !s.restore_rgb) {
            self.write_snapshot(&Snapshot { restore_rgb: true, ..s });
        }
    }

    fn restore_snapshot(&mut self) -> Result<(), String> {
        let Some(snapshot) = self.read_snapshot() else {
            self.forget_snapshot();
            return Ok(());
        };
        let mut s = snapshot.settings;
        if !snapshot.restore_rgb || (s.rgb.is_none() && s.rgb_map.is_none()) {
            (s.rgb, s.rgb_map, s.brightness) = (None, None, None);
        }
        if !s.is_empty() {
            self.apply_profile(&s).map_err(|e| e.message)?;
        }
        if let (true, Some(effect), Some(engine)) = (snapshot.restore_rgb, snapshot.effect, &self.rgb) {
            engine.send(RgbMsg::Effect(effect.clone()));
            self.set_effect(Some(effect));
        }
        self.forget_snapshot();
        Ok(())
    }

    /// What was requested; a live reading only for a setting never requested.
    pub(super) fn snapshot_settings(&self) -> ProfileSettings {
        let d = &self.desired;
        let target = self.target_saved.as_ref();
        let live = self.shared.live.read().unwrap_or_else(|p| p.into_inner());
        let mut s = ProfileSettings {
            power_profile: d.power_profile.or_else(|| live.profile.value.as_deref().and_then(|p| serde_json::from_value(Value::from(p)).ok())),
            boost_enabled: d.boost_enabled.or(live.boost.value),
            cpu_max_mhz: Some(d.cpu_max_mhz.unwrap_or_else(|| self.unrequested_ceiling())),
            gpu_max_mhz: Some(d.gpu_max_mhz.unwrap_or_else(|| target.map_or(self.gpu.requested, |t| t.gpu_mhz).unwrap_or(0))),
            cpu_epp: d.cpu_epp.or_else(|| live.epp.value.as_deref().and_then(r9t_protocol::profile::Epp::parse)),
            fan: d.fan.clone().or_else(|| {
                Some(match target.map_or(&self.authority.mode, |t| &t.mode) {
                    Mode::Auto | Mode::Target(_) => FanSetting::Auto,
                    Mode::Boost => FanSetting::Boost,
                    Mode::Manual { cpu, gpu } => FanSetting::Manual { cpu: *cpu, gpu: *gpu },
                    Mode::Curve { curve, .. } => FanSetting::Curve { points: curve.points.clone(), interpolation: curve.interpolation },
                })
            }),
            ..Default::default()
        };
        if let Some(hal) = &self.rgb_hal {
            let brightness = d.brightness.or_else(|| {
                let max = hal.max_brightness().max(1);
                let level = self.saved_brightness.or_else(|| hal.brightness().ok())?;
                Some(((level.min(max) * 100 + max / 2) / max) as u8)
            });
            if let Some(b) = brightness {
                s.rgb = d.rgb;
                s.rgb_map = d.rgb_map.clone();
                if s.rgb.is_none() && s.rgb_map.is_none() {
                    s.rgb_map = hal.read_frame().ok();
                }
                s.brightness = (s.rgb.is_some() || s.rgb_map.is_some()).then_some(b);
            }
        }
        s
    }

    /// CPU ceiling to restore when none was ever requested (0 = none). With boost off
    /// the driver reports a clamped value, which is not a ceiling.
    fn unrequested_ceiling(&self) -> u32 {
        if !matches!(self.cpu.boost(), Ok(Some(true))) {
            return 0;
        }
        // A temperature target's lowered ceiling is not the one to come back to.
        let Some(mut values) = self.target_saved.as_ref().map(|t| t.cpu.clone()).or_else(|| self.cpu.snapshot_max().ok()) else { return 0 };
        values.dedup_by(|a, b| a.1 == b.1);
        let [(policy, khz)] = values.as_slice() else { return 0 };
        let hardware = self.fs.parse::<u32>(format!("/sys/devices/system/cpu/cpufreq/{policy}/cpuinfo_max_freq"));
        match (khz.trim().parse::<u32>(), hardware) {
            (Ok(k), Ok(max)) if k < max => k / 1000,
            _ => 0,
        }
    }

    // ---------------- Turbo on battery ----------------

    fn turbo_active(&self) -> bool {
        match self.active_profile.as_deref() {
            Some(n) => matches!(n, "turbo" | "senaryo:turbo"),
            None => matching_profile(&self.desired, &self.automation.doc).as_deref() == Some("turbo"),
        }
    }

    /// Start-up on battery with Turbo stored: the daily mode is restored instead.
    pub(super) fn leave_turbo_at_start(&mut self) {
        if self.power.source() == Source::Battery && self.turbo_active() {
            self.remember(&daily());
            self.note("turbo_battery", true, "Pilde açılış: Turbo yerine Günlük mod uygulanıyor.");
        }
    }

    pub(super) fn check_turbo_on_battery(&mut self, now: Instant) {
        if self.power.source() != Source::Battery {
            self.battery_since = None;
            return;
        }
        let since = *self.battery_since.get_or_insert(now);
        if now.saturating_duration_since(since) < BATTERY_DEBOUNCE || self.target_saved.is_some() || !self.turbo_active() {
            return;
        }
        // The user's own battery rule goes first, unless an app rule keeps it from applying.
        // It is only waited for, except when it asks for Turbo itself.
        if let Some(name) = self.automation.doc.automation.battery.as_ref().filter(|_| !self.automation.paused && !self.automation.in_app_rule()) {
            let turbo = presets::thermal_preset("turbo").expect("known preset");
            if now.saturating_duration_since(since) < BATTERY_RULE_WAIT || self.automation.doc.profiles.get(name).is_some_and(|p| describes(&turbo, p)) {
                return;
            }
        }
        let s = daily();
        self.auto_retry = None;
        self.remember(&s);
        self.active_profile = None;
        // Each setting on its own, retried like a start-up restore.
        self.unrestored = ProfileSettings { gpu_max_mhz: s.gpu_max_mhz.filter(|_| self.gpu.applied() != Some(0)), rgb: None, ..s };
        self.note("turbo_battery", true, "Priz çekildi: Turbo kapatıldı, Günlük moda geçildi.");
        let errors = self.restore_pass();
        self.restore_retry = waiting(&self.unrestored).then(|| Backoff::first(now));
        if !errors.is_empty() {
            self.note("turbo_battery", false, format!("Günlük modun bazı ayarları uygulanamadı, yeniden denenecek: {}", errors.join("; ")));
        }
        self.gpu_restore = self.unrestored.gpu_max_mhz.map(|_| (now, 1));
        self.retry_gpu_restore(now);
        self.show_restored();
    }
}

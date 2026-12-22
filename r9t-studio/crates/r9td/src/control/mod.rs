//! Control mode: the single writer. One thread owns every hardware write; RPCs are
//! queued to it. The 1 s control loop renews the fan lease only from a fresh sample,
//! applies the guard and stall detection, watches for foreign cpufreq writes
//! (nvidia-powerd), runs automation and notifies the systemd watchdog.

pub mod power;
mod restore;
pub mod rgb;
pub mod sleep;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use r9t_hal::cpufreq::Cpufreq;
use r9t_hal::fan::{FanBridge, FanCommand, SysfsFan};
use r9t_hal::gpu::Nvml;
use r9t_hal::power::{Power, Source};
use r9t_hal::rgb::Rgb;
use r9t_hal::{HalError, Sysfs};
use r9t_protocol::policy::PolicyDocument;
use r9t_protocol::presets::{self, FanPreset};
use r9t_protocol::profile::{FanCurve, FanSetting, ProfileSettings, DUTY_FLOOR};
use r9t_protocol::rpc::{code, Call, RgbEffect, RpcError, SessionEvent};
use r9t_protocol::snapshot::{AuthoritySnapshot, AuthorityState};

use crate::audit::{Audit, Event};
use crate::policy::{Action, Automation, Observation};
use crate::sampler::{unix_ms, Shared};
use crate::server::Peer;
use crate::thermal::stall::{StallAction, StallDetector};
use crate::thermal::target::{validate_targets, TemperatureTarget};
use crate::thermal::{Authority, Decision, Mode};

use power::{AnyGpu, GpuClocks, PowerState, Ppd};
use restore::{AutoRetry, Backoff};
use rgb::{Inhibit, Msg as RgbMsg, RgbEngine};

/// Lease renewal period; the kernel lease is 15 s (safety invariant 1).
pub const RENEW: Duration = Duration::from_secs(3);
/// A sample older than this never renews the lease.
pub const FRESH_MS: u64 = 5000;
/// The kernel lease (safety invariant 1).
const LEASE: Duration = Duration::from_secs(15);
/// After a fan command changes, RPM lags the reported duty while the fan spins up
/// (e.g. EC auto → saved 100 % on start-up); stall samples wait this long.
pub const SPINUP: Duration = Duration::from_secs(6);
/// A snapshot from before a restart waits this long for the session to report games.
const RECOVERY_WAIT: Duration = Duration::from_secs(60);
/// A restarting session (package upgrade) may take this long to report its games again.
const SESSION_GRACE: Duration = Duration::from_secs(10);
/// Rise in duty that lets RPM lag again (`SPINUP`); smaller curve steps do not.
const SPINUP_STEP: u8 = 15;
/// Start-up restore of the GPU ceiling: NVML may need minutes after boot (preflight).
const GPU_RESTORE_RETRY: Duration = Duration::from_secs(10);
const GPU_RESTORE_ATTEMPTS: u8 = 30;

pub enum Msg {
    Call { call: Call, peer: Peer, conn_id: u64, reply: mpsc::Sender<Result<Value, RpcError>> },
    ConnClosed(u64),
    Sleep { entering: bool, ack: mpsc::Sender<()> },
    Shutdown(mpsc::Sender<()>),
}

#[derive(Clone)]
pub struct ControlHandle {
    tx: mpsc::Sender<Msg>,
}

impl ControlHandle {
    pub fn call(&self, call: Call, peer: Peer, conn_id: u64) -> Result<Value, RpcError> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(Msg::Call { call, peer, conn_id, reply })
            .map_err(|_| RpcError::new(code::INTERNAL, "kontrol iş parçacığı yok"))?;
        rx.recv_timeout(Duration::from_secs(30)).map_err(|_| RpcError::new(code::BUSY, "kontrol zaman aşımı"))?
    }

    pub fn conn_closed(&self, conn_id: u64) {
        let _ = self.tx.send(Msg::ConnClosed(conn_id));
    }

    pub fn sleep(&self, entering: bool) {
        let (ack, rx) = mpsc::channel();
        if self.tx.send(Msg::Sleep { entering, ack }).is_ok() {
            let _ = rx.recv_timeout(sleep::MAX_DELAY);
        }
    }

    pub fn shutdown(&self) {
        let (ack, rx) = mpsc::channel();
        if self.tx.send(Msg::Shutdown(ack)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(10));
        }
    }
}

struct SessionInfo {
    conn_id: u64,
    uid: u32,
    desktop: String,
    id: String,
}

struct TargetSaved {
    cpu: Vec<(String, String)>,
    expected_cpu_max: Option<Vec<(String, String)>>,
    gpu_mhz: Option<u32>,
    mode: Mode,
}

pub struct Control {
    shared: Arc<Shared>,
    fs: Sysfs,
    fan: SysfsFan,
    cpu: Cpufreq,
    ppd: Ppd,
    gpu: GpuClocks<AnyGpu>,
    power: Power,
    rgb_hal: Option<Arc<Rgb>>,
    rgb: Option<RgbEngine>,
    /// Running keyboard effect (`None` = static colours). Mirrored in `Live` for `rgb_state`.
    effect: Option<RgbEffect>,
    /// The fans fell back to EC auto on their own: a mode that sets its own fan is not
    /// shown as active until a fan setting is applied again (display only).
    fan_fell_back: bool,
    authority: Authority,
    stall: StallDetector,
    stall_boost_until: Option<Instant>,
    fan_changed_at: Option<Instant>,
    last_cmd: Option<FanCommand>,
    last_write: Option<Instant>,
    baseline: PowerState,
    /// CPU ceiling r9td enforces against foreign writes; `None` when there is no ceiling.
    expected_cpu_max: Option<Vec<(String, String)>>,
    last_foreign_check: Instant,
    last_boost_check: Instant,
    /// Last audit note about a foreign boost write (at most one per `FOREIGN_NOTE_EVERY`).
    boost_noted: Option<Instant>,
    /// Same limit for foreign ceiling writes.
    ceiling_noted: Option<Instant>,
    /// Next attempt to restore the GPU ceiling after start-up, and its number.
    gpu_restore: Option<(Instant, u8)>,
    target_saved: Option<TargetSaved>,
    automation: Automation,
    state_dir: PathBuf,
    session: Option<SessionInfo>,
    classes: HashSet<String>,
    idle: bool,
    saved_brightness: Option<u32>,
    sleeping: bool,
    resume_at: Option<Instant>,
    valid_after_resume: u8,
    active_profile: Option<String>,
    audit: Arc<Mutex<Audit>>,
    last_exe_scan: Option<Instant>,
    executables: HashSet<String>,
    desktop_uid: Option<u32>,
    /// Cumulative settings the user asked for; reapplied after a restart.
    desired: ProfileSettings,
    /// Mode settings of `desired` that a restore has not put in force yet (power,
    /// limits, fan). While any is left no mode is shown.
    unrestored: ProfileSettings,
    restore_retry: Option<Backoff>,
    /// A failed automation apply or restore, waiting to be tried again.
    auto_retry: Option<AutoRetry>,
    started: Instant,
    /// The session has said whether a game is running.
    session_reported: bool,
    /// An `auto` write on release failed and was noted.
    idle_auto_failed: bool,
    battery_since: Option<Instant>,
    /// Duty the last spin-up grace was given for, lowered while the duty falls.
    spin_ref: (u8, u8),
    /// The session went away; its games stay until it reports again or the grace ends.
    session_lost: Option<Instant>,
    /// What the current call has set (`remember`).
    touched: ProfileSettings,
}

/// Defaults captured at the first control start of a trial (`r9t-switch` clears it).
pub const BASELINE: &str = "baseline.json";
/// Last requested settings, reapplied on restart (plan Faz 3: ≤ 5 s).
pub const LAST: &str = "last.json";
/// Running keyboard effect, restarted after a restart. Separate from `LAST`
/// (`ProfileSettings` rejects unknown fields and is also a user document).
pub const EFFECT: &str = "effect.json";
const BOOST_CHECK: Duration = Duration::from_secs(2);
const FOREIGN_NOTE_EVERY: Duration = Duration::from_secs(600);

/// Yüksek frekanslı çağrılar (RGB karesi, oturum olayı) denetim kaydını doldurmasın.
fn audited(method: &str) -> bool {
    !matches!(method, "rgb_frame" | "session_event")
}

fn hal(e: HalError) -> RpcError {
    let c = match e {
        HalError::Permission(_) => code::UNAUTHORIZED,
        HalError::Unsupported(_) => code::UNSUPPORTED,
        HalError::Busy(_) => code::BUSY,
        HalError::Invalid(_) => code::INVALID_PARAMS,
        _ => code::HARDWARE,
    };
    RpcError::new(c, e.to_string())
}

fn ok(message: impl Into<String>, verified: bool) -> Result<Value, RpcError> {
    Ok(json!({"verified": verified, "message": message.into()}))
}

/// Writes the fields `s` sets over `d`; a colour and a colour map replace each other.
fn merge(d: &mut ProfileSettings, s: &ProfileSettings) {
    macro_rules! take {
        ($($f:ident),*) => { $( if s.$f.is_some() { d.$f = s.$f.clone(); } )* };
    }
    take!(power_profile, boost_enabled, cpu_max_mhz, gpu_max_mhz, cpu_epp, fan, brightness);
    if s.rgb.is_some() {
        d.rgb = s.rgb;
        d.rgb_map = None;
    }
    if s.rgb_map.is_some() {
        d.rgb_map = s.rgb_map.clone();
        d.rgb = None;
    }
}

/// Every power, limit and fan setting of `s` is the one last requested.
fn describes(s: &ProfileSettings, desired: &ProfileSettings) -> bool {
    macro_rules! same {
        ($($f:ident),*) => { $( (s.$f.is_none() || s.$f == desired.$f) )&&* };
    }
    same!(power_profile, boost_enabled, cpu_max_mhz, gpu_max_mhz, cpu_epp, fan)
}

/// Name of the mode (or complete saved profile) that the requested settings amount to;
/// used at start-up, where only the settings are stored.
fn matching_profile(desired: &ProfileSettings, doc: &PolicyDocument) -> Option<String> {
    let complete = |s: &ProfileSettings| s.power_profile.is_some() && s.boost_enabled.is_some() && s.cpu_max_mhz.is_some() && s.gpu_max_mhz.is_some() && s.fan.is_some();
    presets::THERMAL_PRESETS
        .iter()
        .find(|p| presets::thermal_preset(p.key).is_some_and(|s| describes(&s, desired)))
        .map(|p| p.key.to_owned())
        .or_else(|| doc.profiles.iter().find(|(_, s)| complete(s) && describes(s, desired)).map(|(n, _)| n.clone()))
}

impl Control {
    /// Start-up sequence for control mode. Fails (→ daemon stays read-only) when the
    /// fan bridge version is not one of `r9t_hal::fan::SUPPORTED_VERSIONS`.
    pub fn start(shared: Arc<Shared>, fs: Sysfs, state_dir: &Path, audit: Arc<Mutex<Audit>>) -> Result<(Self, ControlHandle, mpsc::Receiver<Msg>), String> {
        Self::start_with(shared, fs, state_dir, audit, Ppd::new(), Box::new(crate::nvml_preflight))
    }

    /// `start` with injectable PPD and NVML preflight (tests keep both off the real system).
    fn start_with(
        shared: Arc<Shared>,
        fs: Sysfs,
        state_dir: &Path,
        audit: Arc<Mutex<Audit>>,
        ppd: Ppd,
        preflight: r9t_hal::gpu::Preflight,
    ) -> Result<(Self, ControlHandle, mpsc::Receiver<Msg>), String> {
        let fan = SysfsFan::new(fs.clone());
        let version = fan.version();
        if !r9t_hal::fan::supported_version(version.as_deref()) {
            return Err(r9t_hal::fan::version_refusal(version.as_deref()));
        }
        // 0.3.0: a sweep cut short (SIGKILL) may have left the test-only low duty on.
        if version.as_deref() == Some("0.3.0") {
            if let Err(e) = fan.set_allow_low_duty(false) {
                eprintln!("r9td: allow_low_duty kapatılamadı: {e}");
            }
        }
        // Safety invariant 1: start from firmware control.
        let st = fan.status().map_err(|e| format!("r9t_fan status: {e}"))?;
        if !st.is_auto() {
            fan.control(FanCommand::Auto).map_err(|e| format!("auto yazılamadı: {e}"))?;
            std::thread::sleep(Duration::from_millis(500));
            let st = fan.status().map_err(|e| format!("r9t_fan status: {e}"))?;
            if !st.is_auto() {
                return Err("açılışta fan auto doğrulanamadı".into());
            }
        }
        let cpu = Cpufreq::new(fs.clone());
        let mut gpu = GpuClocks::new(AnyGpu(Box::new(Nvml::new(fs.clone()).with_preflight(preflight))), state_dir);
        if let Ok(true) = gpu.recover() {
            eprintln!("r9td: önceki çalıştırmadan kalan GPU saat kilidi sıfırlandı");
        }
        recover_target_journal(&cpu, state_dir);
        // Baseline read only now, after the legacy service stopped (plan invariant 2),
        // and persisted so a crash/restart restores the same defaults (ExecStopPost too).
        let baseline_path = state_dir.join(BASELINE);
        let baseline = match std::fs::read(&baseline_path).ok().and_then(|b| serde_json::from_slice::<PowerState>(&b).ok()) {
            Some(b) => b,
            None => {
                let b = power::capture(&cpu, Some(&ppd), &gpu);
                let _ = write_atomic(&baseline_path, &serde_json::to_vec(&b).unwrap_or_default());
                b
            }
        };
        let desired = std::fs::read(state_dir.join(LAST))
            .ok()
            .and_then(|b| serde_json::from_slice::<ProfileSettings>(&b).ok())
            .unwrap_or_default();
        let rgb_hal = Rgb::discover(fs.clone()).ok().map(Arc::new);
        let rgb = rgb_hal.as_ref().map(|r| {
            let _ = r.release_buffer();
            let base = r.read_frame().unwrap_or_else(|_| rgb::solid([255, 255, 255]));
            RgbEngine::start(r.clone(), base)
        });
        let policy_path = state_dir.join("policy.json");
        let doc = std::fs::read(&policy_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<PolicyDocument>(&b).ok())
            .filter(|d| d.validate().is_ok())
            .unwrap_or_default();
        let paused = state_dir.join("policy.paused").exists();
        let mut automation = Automation::new(doc, paused);
        if state_dir.join(restore::SNAPSHOT).exists() {
            if paused {
                let _ = remove_if_present(&state_dir.join(restore::SNAPSHOT));
            } else {
                automation.resume_app_rule();
            }
        }
        let (tx, rx) = mpsc::channel();
        let duty_floor = fan.duty_floor();
        eprintln!("r9td: fan tabanı %{duty_floor} (r9t_fan min_duty)");
        let c = Self {
            power: Power::new(fs.clone()),
            shared,
            fs,
            fan,
            cpu,
            ppd,
            gpu,
            rgb_hal,
            rgb,
            effect: None,
            fan_fell_back: false,
            authority: Authority::with_floor(duty_floor),
            stall: StallDetector::default(),
            stall_boost_until: None,
            fan_changed_at: None,
            last_cmd: None,
            last_write: None,
            baseline,
            expected_cpu_max: None,
            last_foreign_check: Instant::now(),
            last_boost_check: Instant::now(),
            boost_noted: None,
            ceiling_noted: None,
            gpu_restore: None,
            target_saved: None,
            state_dir: state_dir.to_path_buf(),
            session: None,
            classes: HashSet::new(),
            idle: false,
            saved_brightness: None,
            sleeping: false,
            resume_at: None,
            valid_after_resume: 0,
            active_profile: None,
            automation,
            audit,
            last_exe_scan: None,
            executables: HashSet::new(),
            desktop_uid: None,
            desired,
            unrestored: ProfileSettings::default(),
            restore_retry: None,
            auto_retry: None,
            started: Instant::now(),
            session_reported: false,
            idle_auto_failed: false,
            battery_since: None,
            spin_ref: (0, 0),
            session_lost: None,
            touched: ProfileSettings::default(),
        };
        Ok((c, ControlHandle { tx }, rx))
    }

    pub fn run(mut self, rx: mpsc::Receiver<Msg>, notify: impl Fn(&str)) {
        self.startup();
        let mut next_tick = Instant::now();
        loop {
            let timeout = next_tick.saturating_duration_since(Instant::now());
            match rx.recv_timeout(timeout) {
                Ok(Msg::Call { call, peer, conn_id, reply }) => {
                    let started = Instant::now();
                    let name = call.name();
                    let r = self.handle(call, &peer, conn_id);
                    if audited(name) {
                        self.record(name, &peer, r.is_ok(), started, r.as_ref().err().map(|e| e.message.clone()).unwrap_or_default());
                    }
                    let _ = reply.send(r);
                    self.publish();
                }
                Ok(Msg::ConnClosed(id)) => {
                    self.session_closed(id, Instant::now());
                }
                Ok(Msg::Sleep { entering, ack }) => {
                    if entering {
                        self.before_sleep();
                    } else {
                        self.sleeping = false;
                        self.resume_at = Some(Instant::now());
                        self.valid_after_resume = 0;
                    }
                    let _ = ack.send(());
                }
                Ok(Msg::Shutdown(ack)) => {
                    self.shutdown();
                    let _ = ack.send(());
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.shutdown();
                    return;
                }
            }
            if Instant::now() >= next_tick {
                self.tick();
                notify("WATCHDOG=1");
                next_tick = Instant::now() + Duration::from_secs(1);
            }
        }
    }

    fn session_closed(&mut self, conn_id: u64, now: Instant) {
        if self.session.as_ref().is_some_and(|s| s.conn_id == conn_id) {
            self.session = None;
            self.session_lost = Some(now);
            self.set_idle(false);
        }
    }

    fn expire_session(&mut self, now: Instant) {
        if self.session_lost.is_some_and(|t| now.saturating_duration_since(t) >= SESSION_GRACE) {
            self.session_lost = None;
            self.classes.clear();
        }
    }

    fn startup(&mut self) {
        // Read first: restoring the colours ends (and forgets) the running effect.
        let effect = self.load_effect();
        if !self.desired.is_empty() {
            self.leave_turbo_at_start();
            self.restore_desired();
        }
        if let (Some(e), Some(engine)) = (effect, &self.rgb) {
            engine.send(RgbMsg::Effect(e.clone()));
            self.set_effect(Some(e));
        }
        self.publish();
    }

    fn load_effect(&self) -> Option<RgbEffect> {
        let e = serde_json::from_slice(&std::fs::read(self.state_dir.join(EFFECT)).ok()?).ok()?;
        match e {
            RgbEffect::Breathing { .. } | RgbEffect::ThermalGradient => Some(e),
            RgbEffect::Wave { speed: 1..=10, .. } => Some(e),
            _ => None,
        }
    }

    /// Tracks the running effect for clients and keeps it across restarts.
    /// Audio-reactive is not kept: it needs the session to push frames.
    fn set_effect(&mut self, effect: Option<RgbEffect>) {
        self.effect = effect.filter(|e| !matches!(e, RgbEffect::Static));
        self.shared.live.write().unwrap_or_else(|p| p.into_inner()).rgb_effect = self.effect.clone();
        let path = self.state_dir.join(EFFECT);
        let saved = match &self.effect {
            Some(e) if !matches!(e, RgbEffect::AudioReactive) => write_atomic(&path, &serde_json::to_vec(e).unwrap_or_default()),
            _ => remove_if_present(&path),
        };
        if let Err(e) = saved {
            self.note("rgb_effect", false, format!("klavye efekti kaydedilemedi: {e}"));
        }
    }

    fn record(&self, method: &str, peer: &Peer, ok: bool, started: Instant, message: String) {
        self.audit.lock().unwrap_or_else(|p| p.into_inner()).record(Event {
            time_ms: unix_ms(),
            method: method.into(),
            ok,
            uid: Some(peer.uid),
            pid: Some(peer.pid),
            duration_ms: started.elapsed().as_millis() as u64,
            message,
        });
    }

    fn note(&self, method: &str, ok: bool, message: impl Into<String>) {
        self.audit.lock().unwrap_or_else(|p| p.into_inner()).record(Event {
            time_ms: unix_ms(),
            method: method.into(),
            ok,
            uid: None,
            pid: None,
            duration_ms: 0,
            message: message.into(),
        });
    }

    fn publish(&self) {
        let owns = !matches!(self.authority.mode, Mode::Auto) || self.authority.guard.active();
        self.shared.owns_fans.store(owns, Ordering::Relaxed);
        let locked = self.gpu.applied();
        let mut live = self.shared.live.write().unwrap_or_else(|p| p.into_inner());
        live.gpu_locked_mhz.set(locked, Instant::now());
        live.authority = Some(AuthoritySnapshot {
            state: AuthorityState::Control,
            reason: match &self.authority.mode {
                Mode::Auto => "EC otomatik".into(),
                Mode::Boost => "maksimum fan".into(),
                Mode::Manual { cpu, gpu } => format!("manuel %{cpu}/%{gpu}"),
                Mode::Curve { .. } => "fan eğrisi".into(),
                Mode::Target(_) => "sıcaklık hedefi".into(),
            },
            active_profile: self.active_profile.clone(),
            guard_active: self.authority.guard.active(),
            session: self.session.as_ref().map(|s| format!("{}:{}", s.desktop, s.id)),
        });
    }

    // ---------------- fan writes ----------------

    fn write_fan(&mut self, cmd: FanCommand) -> Result<(), HalError> {
        self.fan.control(cmd)?;
        let duty = match cmd {
            FanCommand::Manual { cpu, gpu } => (cpu, gpu),
            FanCommand::Boost => (100, 100),
            FanCommand::Auto => (0, 0),
        };
        // From firmware control (also after an expired lease) or a large step up.
        let from_auto = self.last_cmd.is_none() || self.last_write.is_none_or(|t| t.elapsed() >= LEASE);
        let risen = |new: u8, old: u8| new >= old.saturating_add(SPINUP_STEP);
        if from_auto || risen(duty.0, self.spin_ref.0) || risen(duty.1, self.spin_ref.1) {
            self.fan_changed_at = Some(Instant::now());
            self.spin_ref = duty;
        } else {
            self.spin_ref = (duty.0.min(self.spin_ref.0), duty.1.min(self.spin_ref.1));
        }
        self.last_cmd = Some(cmd);
        self.last_write = Some(Instant::now());
        Ok(())
    }

    /// Writes `auto` and confirms `mode=0` and EC bit 0x40 clear.
    fn fan_auto(&mut self) -> Result<bool, HalError> {
        self.fan.control(FanCommand::Auto)?;
        self.last_write = Some(Instant::now());
        let st = self.fan.status()?;
        if st.is_auto() {
            self.last_cmd = None;
        }
        Ok(st.is_auto())
    }

    /// The thermal guard or a stall boost keeps the fans at full speed.
    fn fans_held(&self) -> bool {
        self.authority.guard.active() || self.stall_boost_until.is_some_and(|t| Instant::now() < t)
    }

    fn set_mode(&mut self, mode: Mode) -> Result<Value, RpcError> {
        let auto = matches!(mode, Mode::Auto);
        let held = self.fans_held();
        self.authority.set_mode(mode);
        self.fan_fell_back = false;
        if !held {
            self.stall = StallDetector::default();
        }
        // While held only the stored mode changes; release hands over (`Decision::Idle`).
        if auto && held {
            return ok("Koruma etkin: fanlar tam hızda kalıyor, sonra EC otomatiğine dönecek.", false);
        }
        if auto {
            return match self.fan_auto() {
                Ok(true) => ok("Fanlar EC otomatiğinde; mod biti doğrulandı.", true),
                Ok(false) => Err(RpcError::new(code::HARDWARE, "auto yazıldı ama mod biti doğrulanamadı")),
                Err(e) => Err(hal(e)),
            };
        }
        // Apply at once with the newest sample (the loop keeps renewing it).
        self.control_step(Instant::now());
        ok("Fan hedefi uygulandı; PWM ve RPM doğrulaması kontrol döngüsünde sürüyor.", false)
    }

    fn temps(&self, now: Instant) -> (Option<f32>, Option<f32>, bool) {
        let live = self.shared.live.read().unwrap_or_else(|p| p.into_inner());
        (
            live.cpu_ec_c.fresh(now, FRESH_MS),
            live.gpu_ec_c.fresh(now, FRESH_MS),
            live.thermal_override.fresh(now, 15_000).unwrap_or(false),
        )
    }

    /// One authority decision + write. Renewal only with fresh temperatures.
    fn control_step(&mut self, now: Instant) {
        let (c, g, kernel_override) = self.temps(now);
        if let Some(until) = self.stall_boost_until {
            if now < until {
                if self.last_write.is_none_or(|t| now.duration_since(t) >= RENEW) {
                    let _ = self.write_fan(FanCommand::Boost);
                }
                return;
            }
            self.stall_boost_until = None;
        }
        let decision = self.authority.decide(c, g, kernel_override, now);
        let fresh = c.is_some() && g.is_some();
        match decision {
            // Released (guard, stall boost, target): hand back now, not when the
            // kernel lease ends. Retried every tick until verified.
            Decision::Idle => {
                if self.last_cmd.is_some() {
                    if matches!(self.fan_auto(), Ok(true)) {
                        self.idle_auto_failed = false;
                    } else if !std::mem::replace(&mut self.idle_auto_failed, true) {
                        self.note("fan", false, "EC otomatiğine dönülemedi; yeniden denenecek");
                    }
                }
            }
            Decision::Write(cmd) | Decision::WriteWithLimits { cmd, .. } if !fresh => {
                // Invariant 1: a stale sample never renews the lease; the kernel falls
                // back to auto after 15 s, the authority after 10 s (invariant 8).
                // Guard Boost is the safe direction; write it once from a stale sample,
                // but never renew the same Boost (a stale sample renews no lease).
                if cmd == FanCommand::Boost && self.last_cmd != Some(FanCommand::Boost) {
                    if let Err(e) = self.write_fan(cmd) {
                        self.note("fan", false, format!("fan yazılamadı: {e}"));
                    }
                }
            }
            Decision::Write(cmd) => {
                if self.last_cmd != Some(cmd) || self.last_write.is_none_or(|t| now.duration_since(t) >= RENEW) {
                    if let Err(e) = self.write_fan(cmd) {
                        self.note("fan", false, format!("fan yazılamadı: {e}"));
                    }
                }
            }
            Decision::WriteWithLimits { cmd, cpu_mhz, gpu_mhz } => {
                if let Err(e) = self.write_fan(cmd) {
                    self.note("fan", false, format!("fan yazılamadı: {e}"));
                }
                if let Some(m) = cpu_mhz {
                    if let Err(e) = self.cpu.set_max_mhz(m) {
                        self.stop_target(true, &format!("CPU sınırı yazılamadı: {e}"));
                        return;
                    }
                    self.expected_cpu_max = self.cpu.snapshot_max().ok();
                }
                if let Some(m) = gpu_mhz {
                    if let Err(e) = self.gpu.set(m) {
                        self.stop_target(true, &format!("GPU sınırı yazılamadı: {e}"));
                    }
                }
            }
            Decision::FallbackAuto(reason) => {
                let ok = self.fan_auto().unwrap_or(false);
                self.note("fan", ok, format!("EC otomatiğine dönüldü: {reason}"));
                self.note_fan_fallback();
                if self.target_saved.is_some() {
                    self.stop_target(true, &reason);
                }
            }
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.sleeping {
            return;
        }
        self.retry_gpu_restore(now);
        if let Some(t) = self.resume_at {
            // Invariant 7: 3 s after resume and two valid EC samples before writing.
            let (c, g, _) = self.temps(now);
            if now.duration_since(t) < Duration::from_secs(3) || c.is_none() || g.is_none() {
                return;
            }
            self.valid_after_resume += 1;
            if self.valid_after_resume < 2 {
                return;
            }
            self.resume_at = None;
            self.note("resume", true, "uyanma sonrası politika yeniden uygulanıyor");
        }
        self.control_step(now);
        self.check_stall(now);
        // Before the ceiling check: boost moves the value `scaling_max_freq` reads back.
        if now.duration_since(self.last_boost_check) >= BOOST_CHECK {
            self.last_boost_check = now;
            self.check_foreign_boost(now);
        }
        if now.duration_since(self.last_foreign_check) >= Duration::from_secs(10) {
            self.last_foreign_check = now;
            self.check_foreign_cpu_writes(now);
        }
        self.retry_restore(now);
        self.expire_session(now);
        self.run_automation(now);
        self.retry_automation(now);
        self.check_turbo_on_battery(now);
        self.update_rgb_inhibit();
        self.publish();
    }

    fn check_stall(&mut self, now: Instant) {
        if self.last_cmd.is_none() {
            return;
        }
        let (duty, rpm, rpm_age) = {
            let live = self.shared.live.read().unwrap_or_else(|p| p.into_inner());
            let d = (live.cpu_duty.fresh(now, FRESH_MS), live.gpu_duty.fresh(now, FRESH_MS));
            let r = (live.cpu_rpm.value, live.gpu_rpm.value);
            let age = live.cpu_rpm.at.map(|t| now.duration_since(t));
            (d, r, age)
        };
        let action = match (duty, rpm, rpm_age) {
            ((Some(cd), Some(gd)), (Some(cr), Some(gr)), Some(age)) if age < Duration::from_secs(4) => {
                if self.fan_changed_at.is_some_and(|t| now.saturating_duration_since(t) < SPINUP) {
                    StallAction::None
                } else {
                    self.stall.sample((cd, gd), (cr as i32, gr as i32), now)
                }
            }
            // -ERANGE clears both RPMs and refreshes `at` every sample, so a fresh
            // None means `status` is still failing: escalate after 10 s of this.
            (_, (None, _) | (_, None), Some(age)) if age < Duration::from_secs(4) => self.stall.status_error(now),
            (_, _, Some(age)) if age >= Duration::from_secs(10) => self.stall.status_error(now),
            _ => StallAction::None,
        };
        match action {
            StallAction::None => {}
            StallAction::Boost => {
                self.stall_boost_until = Some(now + Duration::from_secs(10));
                let _ = self.write_fan(FanCommand::Boost);
                // Full speed gets its spin-up time before it is judged, however small the step.
                self.fan_changed_at = Some(now);
                self.note("stall", false, "fan durması şüphesi: iki fan %100");
            }
            StallAction::Auto => {
                // The target owns CPU/GPU ceilings; hand them back before auto.
                if self.target_saved.is_some() {
                    self.stop_target(true, "fan durması");
                }
                self.authority.set_mode(Mode::Auto);
                self.note_fan_fallback();
                self.stall_boost_until = None;
                let ok = self.fan_auto().unwrap_or(false);
                self.note("stall", ok, "fan durması sürdü: EC otomatiğine dönüldü");
            }
        }
    }

    /// power-profiles-daemon writes `boost=1` for balanced/performance on every profile
    /// change, AC/battery change and its own start. A requested "off" is enforced; a
    /// requested "on" is not, so power-saver chosen elsewhere may still turn it off.
    fn check_foreign_boost(&mut self, now: Instant) {
        if self.desired.boost_enabled != Some(false) || !matches!(self.cpu.boost(), Ok(None | Some(true))) {
            return;
        }
        let r = self.cpu.set_boost(false);
        if self.boost_noted.is_none_or(|t| now.saturating_duration_since(t) >= FOREIGN_NOTE_EVERY) {
            self.boost_noted = Some(now);
            match r {
                Ok(()) => self.note("cpu_boost", true, "CPU boost başka bir süreç tarafından açıldı (power-profiles-daemon?); yeniden kapatıldı"),
                Err(e) => self.note("cpu_boost", false, format!("CPU boost yeniden kapatılamadı: {e}")),
            }
        }
    }

    /// nvidia-powerd (Dynamic Boost) may rewrite `scaling_max_freq`; detect and reapply.
    fn check_foreign_cpu_writes(&mut self, now: Instant) {
        let Some(expected) = &self.expected_cpu_max else { return };
        let Ok(current) = self.cpu.snapshot_max() else { return };
        if &current != expected {
            let msg = "scaling_max_freq başka bir süreç tarafından değiştirildi (nvidia-powerd?); yeniden uygulanıyor";
            let _ = self.cpu.restore_max(expected);
            if self.ceiling_noted.is_none_or(|t| now.saturating_duration_since(t) >= FOREIGN_NOTE_EVERY) {
                self.ceiling_noted = Some(now);
                self.note("cpu_limit", false, msg);
            }
        }
    }

    fn update_rgb_inhibit(&mut self) {
        let lid_closed = self.fs.list("/proc/acpi/button/lid").iter().any(|l| {
            self.fs.read(format!("/proc/acpi/button/lid/{l}/state")).is_ok_and(|s| s.contains("closed"))
        });
        let inhibit = Inhibit { battery: self.power.source() == Source::Battery, idle: self.idle, lid_closed };
        if let Some(r) = &self.rgb {
            r.send(RgbMsg::Inhibit(inhibit));
            if let Some(c) = self.shared.live.read().unwrap_or_else(|p| p.into_inner()).cpu_ec_c.value {
                r.send(RgbMsg::CpuTemp(c));
            }
        }
    }

    fn set_idle(&mut self, idle: bool) {
        if idle == self.idle {
            return;
        }
        self.idle = idle;
        let Some(r) = &self.rgb_hal else { return };
        if idle {
            if let Ok(b) = r.brightness() {
                if b > 0 {
                    self.saved_brightness = Some(b);
                    let _ = r.set_brightness(0);
                }
            }
        } else {
            self.restore_brightness();
        }
    }

    /// Puts back the brightness idle turned off, unless somebody changed it meanwhile.
    fn restore_brightness(&mut self) {
        if let (Some(r), Some(b)) = (&self.rgb_hal, self.saved_brightness.take()) {
            if r.brightness().ok() == Some(0) {
                let _ = r.set_brightness(b);
            }
        }
    }

    // ---------------- profiles ----------------

    fn apply_fan_setting(&mut self, f: &FanSetting) -> Result<(), RpcError> {
        f.validate().map_err(|e| RpcError::new(code::INVALID_PARAMS, e.0))?;
        let mode = match f {
            FanSetting::Auto => Mode::Auto,
            FanSetting::Boost => Mode::Boost,
            FanSetting::Manual { cpu, gpu } => Mode::Manual { cpu: *cpu, gpu: *gpu },
            FanSetting::Curve { points, interpolation } => {
                Mode::Curve { curve: FanCurve { points: points.clone(), interpolation: *interpolation }, smoothers: None }
            }
            FanSetting::Preset { preset } => match presets::fan_preset(preset) {
                Some(FanPreset::Curve(c)) => Mode::Curve { curve: c, smoothers: None },
                Some(FanPreset::Boost) => Mode::Boost,
                None => return Err(RpcError::new(code::INVALID_PARAMS, "Bilinmeyen fan profili.")),
            },
        };
        self.set_mode(mode).map(|_| ())
    }

    fn brightness_level(&self, pct: u8) -> u32 {
        let max = self.rgb_hal.as_ref().map(|r| r.max_brightness()).unwrap_or(50);
        (u32::from(pct.min(100)) * max + 50) / 100
    }

    fn apply_rgb(&mut self, frame: rgb::Frame, brightness_pct: u8) -> Result<(), RpcError> {
        let level = self.brightness_level(brightness_pct);
        let (Some(engine), Some(r)) = (&self.rgb, &self.rgb_hal) else {
            return Err(RpcError::new(code::UNSUPPORTED, "126 kanallı RGB arayüzü yok"));
        };
        engine.send(RgbMsg::Static(frame));
        let r = r.set_brightness(level).map_err(hal);
        self.set_effect(None);
        r
    }

    /// Full profile: power part atomically (with rollback), then RGB and fan.
    /// Merges `s` into the persisted desired state.
    fn remember(&mut self, s: &ProfileSettings) {
        // What has just been applied is no longer waiting to be restored.
        macro_rules! done {
            ($($f:ident),*) => { $( if s.$f.is_some() { self.unrestored.$f = None; } )* };
        }
        done!(power_profile, boost_enabled, cpu_max_mhz, gpu_max_mhz, cpu_epp, fan);
        merge(&mut self.touched, s);
        merge(&mut self.desired, s);
        let _ = write_atomic(&self.state_dir.join(LAST), &serde_json::to_vec(&self.desired).unwrap_or_default());
    }

    fn apply_profile(&mut self, s: &ProfileSettings) -> Result<Value, RpcError> {
        let r = self.apply_profile_inner(s);
        if r.is_ok() {
            self.remember(s);
        }
        r
    }

    fn apply_partial(&mut self, s: &ProfileSettings) -> Result<Value, RpcError> {
        let r = self.apply_profile(s);
        if r.is_ok() {
            self.recheck_active();
        }
        r
    }

    /// Settings behind a shown mode name (preset, scenario or saved profile).
    fn mode_settings(&self, name: &str) -> Option<ProfileSettings> {
        let key = match name {
            "senaryo:quiet" => "quiet",
            "senaryo:balanced" => "daily_cool",
            "senaryo:game" => "gaming_cool",
            "senaryo:turbo" => "turbo",
            other => other,
        };
        presets::thermal_preset(key).or_else(|| self.automation.doc.profiles.get(key).cloned())
    }

    fn sets_own_fan(&self, name: &str) -> bool {
        !self.mode_settings(name).is_some_and(|s| matches!(s.fan, None | Some(FanSetting::Auto)))
    }

    /// Mode the requested settings amount to, leaving out one whose fan setting is not
    /// in force after a fallback to EC auto.
    fn match_desired(&self) -> Option<String> {
        if !self.unrestored.is_empty() {
            return None;
        }
        matching_profile(&self.desired, &self.automation.doc).filter(|n| !(self.fan_fell_back && self.sets_own_fan(n)))
    }

    fn note_fan_fallback(&mut self) {
        self.fan_fell_back = true;
        if self.active_profile.as_deref().is_some_and(|n| self.sets_own_fan(n)) {
            self.active_profile = None;
        }
    }

    /// After a single setting changed: keep the shown mode only while it still describes
    /// what was requested, and show a mode the change led back to.
    fn recheck_active(&mut self) {
        let holds = self.active_profile.as_deref().and_then(|n| self.mode_settings(n)).is_some_and(|s| describes(&s, &self.desired));
        if !holds {
            self.active_profile = self.match_desired();
        }
    }

    /// Adds the settings a partial request would silently undo: setting the power profile
    /// makes ppd turn boost on, and a boost change moves the ceiling the driver reports
    /// (a stale expectation made `check_foreign_cpu_writes` fight itself every 10 s).
    fn with_dependents(&self, s: &ProfileSettings) -> ProfileSettings {
        let mut s = s.clone();
        if s.power_profile.is_some() && s.boost_enabled.is_none() && self.desired.boost_enabled == Some(false) {
            s.boost_enabled = Some(false);
        }
        if s.boost_enabled.is_some() && s.cpu_max_mhz.is_none() && self.expected_cpu_max.is_some() {
            s.cpu_max_mhz = self.desired.cpu_max_mhz;
        }
        s
    }

    fn apply_profile_inner(&mut self, s: &ProfileSettings) -> Result<Value, RpcError> {
        s.validate().map_err(|e| RpcError::new(code::INVALID_PARAMS, e.0))?;
        if self.target_saved.is_some() {
            self.stop_target(false, "profil uygulanıyor");
        }
        let s = &self.with_dependents(s);
        power::apply(&self.cpu, &self.ppd, &mut self.gpu, s).map_err(hal)?;
        if let Some(mhz) = s.cpu_max_mhz {
            // 0 = no ceiling: scaling_max_freq is left to the platform (nvidia-powerd
            // Dynamic Boost may lower it to move power to the GPU).
            self.expected_cpu_max = if mhz == 0 { None } else { self.cpu.snapshot_max().ok() };
        }
        if let (Some(c), Some(b)) = (s.rgb, s.brightness) {
            self.apply_rgb(rgb::solid(c), b)?;
        }
        if let (Some(m), Some(b)) = (&s.rgb_map, s.brightness) {
            self.apply_rgb(m.clone(), b)?;
        }
        if let Some(f) = &s.fan {
            self.apply_fan_setting(f)?;
        }
        let gpu_note = if s.gpu_max_mhz.is_some_and(|m| m > 0) { " GPU sınırının bağımsız geri okuması yok." } else { "" };
        ok(format!("Profil uygulandı; geri okunabilen ayarlar doğrulandı.{gpu_note}"), s.fan.is_none() && s.gpu_max_mhz.is_none())
    }

    // ---------------- temperature target ----------------

    fn start_target(&mut self, cpu_t: u8, gpu_t: u8) -> Result<Value, RpcError> {
        validate_targets(cpu_t, gpu_t).map_err(|m| RpcError::new(code::INVALID_PARAMS, m))?;
        let now = Instant::now();
        let (c, g, _) = self.temps(now);
        let (Some(c), Some(g)) = (c, g) else {
            return Err(RpcError::new(code::HARDWARE, "Güncel CPU/GPU EC sıcaklığı yok."));
        };
        // A running target's lowered ceilings/limits would otherwise be saved as the
        // new baseline; release it so this target reads the real ceilings.
        if self.target_saved.is_some() {
            self.stop_target(false, "yeni hedef");
        }
        let limits = self.cpu.limits().map_err(hal)?;
        let snapshot = self.cpu.snapshot_max().map_err(hal)?;
        let cpu_ceiling = limits.max_mhz.unwrap_or(limits.allowed_max_mhz);
        let gpu_max = self.shared.live.read().unwrap_or_else(|p| p.into_inner()).gpu_max_clock_mhz.value.unwrap_or(3090);
        let gpu_ceiling = self.gpu.requested.unwrap_or(gpu_max).min(gpu_max);
        // Persist before the first write; start-up restores CPU policies from it.
        let journal: serde_json::Map<String, Value> = snapshot.iter().map(|(p, v)| (p.clone(), Value::from(v.parse::<u64>().unwrap_or(0)))).collect();
        write_atomic(&self.state_dir.join("temp-target-recovery.json"), &serde_json::to_vec(&journal).unwrap_or_default())
            .map_err(|e| RpcError::new(code::HARDWARE, format!("kurtarma kaydı yazılamadı: {e}")))?;
        let prev_mode = std::mem::replace(&mut self.authority.mode, Mode::Auto);
        self.target_saved = Some(TargetSaved {
            cpu: snapshot,
            expected_cpu_max: self.expected_cpu_max.clone(),
            gpu_mhz: self.gpu.requested,
            mode: prev_mode,
        });
        let tt = TemperatureTarget::new((cpu_t, gpu_t), (c, g), (cpu_ceiling, gpu_ceiling), limits.allowed_min_mhz);
        self.authority.set_mode(Mode::Target(Box::new(tt)));
        self.control_step(now);
        ok("Sıcaklık hedefi etkin; fan ve frekans yönetimi başladı. Hedef sıcaklık garanti edilmez.", false)
    }

    /// Returns what could not be restored (empty = everything is back).
    fn stop_target(&mut self, emergency: bool, reason: &str) -> Vec<String> {
        let Some(saved) = self.target_saved.take() else { return Vec::new() };
        let mut errors = Vec::new();
        // A failed GPU reset leaves nothing behind when no ceiling of ours was set.
        let mut harmless = None;
        if let Err(e) = self.cpu.restore_max(&saved.cpu) {
            errors.push(e.to_string());
        }
        // Otherwise the foreign-write check would put the target's last ceiling back.
        self.expected_cpu_max = saved.expected_cpu_max;
        if let Err(e) = self.gpu.set(saved.gpu_mhz.unwrap_or(0)) {
            if saved.gpu_mhz.is_none() && self.gpu.requested.is_none() {
                harmless = Some(errors.len());
            }
            errors.push(e.to_string());
        }
        if emergency {
            self.authority.set_mode(Mode::Auto);
            self.note_fan_fallback();
            if !self.fan_auto().unwrap_or(false) {
                errors.push("fan auto doğrulanamadı".into());
            }
        } else {
            self.authority.set_mode(saved.mode);
        }
        if errors.is_empty() {
            let _ = std::fs::remove_file(self.state_dir.join("temp-target-recovery.json"));
        }
        self.note("temperature_target_stop", errors.is_empty(), format!("{reason} {}", errors.join("; ")));
        if let Some(i) = harmless {
            errors.remove(i);
        }
        errors
    }

    // ---------------- sleep / shutdown ----------------

    fn before_sleep(&mut self) {
        self.sleeping = true;
        if let Some(r) = &self.rgb {
            r.send(RgbMsg::Inhibit(Inhibit { idle: true, ..Default::default() }));
        }
        let ok = self.fan_auto().unwrap_or(false);
        self.note("sleep", ok, if ok { "uyku öncesi fan auto doğrulandı" } else { "uyku öncesi fan auto doğrulanamadı" });
    }

    fn shutdown(&mut self) {
        if self.target_saved.is_some() {
            self.stop_target(true, "kapanış");
        }
        let fan_ok = self.fan_auto().unwrap_or(false);
        let restore = power::restore(&self.cpu, &self.ppd, &mut self.gpu, &self.baseline.clone());
        if let Some(mut r) = self.rgb.take() {
            r.stop();
        }
        if let Some(r) = &self.rgb_hal {
            let _ = r.release_buffer();
        }
        self.restore_brightness();
        self.note("stop", fan_ok && restore.is_ok(), format!("kapanış: fan auto={fan_ok}, sınırlar={:?}", restore.err().map(|e| e.to_string())));
    }

    // ---------------- RPC ----------------

    fn handle(&mut self, call: Call, peer: &Peer, conn_id: u64) -> Result<Value, RpcError> {
        let setting = matches!(
            call,
            Call::Auto(_) | Call::FanBoost(_) | Call::FanPreset(_) | Call::Manual(_) | Call::Curve(_) | Call::Power(_) | Call::Boost(_)
                | Call::ThermalPreset(_) | Call::Profile(_) | Call::ApplyProfile(_) | Call::Scenario(_) | Call::Rgb(_) | Call::RgbMap(_)
                | Call::RgbBrightness(_) | Call::RgbEffect(_) | Call::TemperatureTarget(_)
        );
        let effect = matches!(call, Call::RgbEffect(_));
        let target = matches!(call, Call::TemperatureTarget(_));
        self.touched = ProfileSettings::default();
        let r = self.dispatch(call, peer, conn_id);
        if setting && r.is_ok() {
            let touched = std::mem::take(&mut self.touched);
            self.manual_change(&touched, effect, target);
        }
        r
    }

    fn dispatch(&mut self, call: Call, peer: &Peer, conn_id: u64) -> Result<Value, RpcError> {
        if self.sleeping && !matches!(call, Call::SessionEvent(_)) {
            return Err(RpcError::new(code::BUSY, "Sistem uykuya geçiyor."));
        }
        match call {
            Call::Auto(_) => self.fan_rpc(FanSetting::Auto),
            Call::FanBoost(_) => self.fan_rpc(FanSetting::Boost),
            Call::FanPreset(p) => self.fan_rpc(FanSetting::Preset { preset: p.preset }),
            Call::Manual(p) => {
                let floor = self.authority.duty_floor.max(DUTY_FLOOR);
                if !(floor..=100).contains(&p.cpu) || !(floor..=100).contains(&p.gpu) {
                    return Err(RpcError::new(code::INVALID_PARAMS, format!("CPU/GPU fanı %{floor}–100 olmalı.")));
                }
                self.fan_rpc(FanSetting::Manual { cpu: p.cpu, gpu: p.gpu })
            }
            Call::Curve(p) => {
                self.fan_rpc(FanSetting::Curve { points: p.points, interpolation: p.interpolation })
            }
            Call::Power(p) => self.apply_partial(&ProfileSettings { power_profile: Some(p.profile), ..Default::default() }),
            Call::Boost(p) => self.apply_partial(&ProfileSettings { boost_enabled: Some(p.enabled), ..Default::default() }),
            Call::ThermalPreset(p) => {
                let s = presets::thermal_preset(&p.preset).ok_or_else(|| RpcError::new(code::INVALID_PARAMS, "Bilinmeyen soğutma profili."))?;
                if p.preset == "turbo" {
                    self.require_ac_for_turbo()?;
                }
                let r = self.apply_profile(&s);
                if r.is_ok() {
                    self.active_profile = Some(p.preset);
                }
                r
            }
            Call::Profile(p) => {
                let r = self.apply_profile(&p.settings);
                if r.is_ok() {
                    self.active_profile = self.match_desired();
                }
                r
            }
            Call::ApplyProfile(p) => {
                let s = self.automation.doc.profiles.get(&p.name).cloned().ok_or_else(|| RpcError::new(code::INVALID_PARAMS, "Profil bulunamadı."))?;
                let r = self.apply_profile(&s);
                if r.is_ok() {
                    self.active_profile = Some(p.name);
                }
                r
            }
            Call::Scenario(p) => self.scenario(&p.name),
            Call::Rgb(p) => {
                if p.brightness > 100 {
                    return Err(RpcError::new(code::INVALID_PARAMS, "Parlaklık %0–100 olmalı."));
                }
                self.apply_rgb(rgb::solid(p.rgb), p.brightness)?;
                self.remember(&ProfileSettings { rgb: Some(p.rgb), brightness: Some(p.brightness), ..Default::default() });
                ok("Klavye rengi uygulandı.", true)
            }
            Call::RgbMap(p) => {
                if p.colors.len() != r9t_hal::rgb::CHANNELS || p.brightness > 100 {
                    return Err(RpcError::new(code::INVALID_PARAMS, "126 renk ve %0–100 parlaklık gerekli."));
                }
                self.apply_rgb(p.colors.clone(), p.brightness)?;
                self.remember(&ProfileSettings { rgb_map: Some(p.colors), brightness: Some(p.brightness), ..Default::default() });
                ok("Klavye haritası uygulandı.", true)
            }
            Call::RgbBrightness(p) => {
                if p.brightness > 100 {
                    return Err(RpcError::new(code::INVALID_PARAMS, "Parlaklık %0–100 olmalı."));
                }
                let level = self.brightness_level(p.brightness);
                let r = self.rgb_hal.as_ref().ok_or_else(|| RpcError::new(code::UNSUPPORTED, "126 kanallı RGB arayüzü yok"))?;
                r.set_brightness(level).map_err(hal)?;
                if r.brightness().map_err(hal)? != level {
                    return Err(RpcError::new(code::HARDWARE, "Klavye parlaklığı geri okuması eşleşmedi."));
                }
                self.remember(&ProfileSettings { brightness: Some(p.brightness), ..Default::default() });
                ok("Klavye parlaklığı uygulandı.", true)
            }
            Call::RgbEffect(p) => {
                let r = self.rgb.as_ref().ok_or_else(|| RpcError::new(code::UNSUPPORTED, "RGB yok"))?;
                if let RgbEffect::Wave { speed, .. } = p.effect {
                    if !(1..=10).contains(&speed) {
                        return Err(RpcError::new(code::INVALID_PARAMS, "Dalga hızı 1–10 olmalı."));
                    }
                }
                r.send(RgbMsg::Effect(p.effect.clone()));
                self.set_effect(Some(p.effect));
                ok("Klavye efekti başlatıldı (pilde, boşta ve kapak kapalıyken durur).", true)
            }
            Call::RgbFrame(p) => {
                // polkit'siz yüksek hız yolu: yalnız kayıtlı oturumun bağlantısı.
                if self.session.as_ref().is_none_or(|s| s.conn_id != conn_id) {
                    return Err(RpcError::new(code::UNAUTHORIZED, "Önce session_register gerekli."));
                }
                let r = self.rgb.as_ref().ok_or_else(|| RpcError::new(code::UNSUPPORTED, "RGB yok"))?;
                if p.colors.len() != r9t_hal::rgb::CHANNELS {
                    return Err(RpcError::new(code::INVALID_PARAMS, "126 renk gerekli."));
                }
                // Başka efekt ya da renk geldiyse ajan yakalamayı bıraksın. Boşta, pil ve
                // kapak kapalı durumu efekti değiştirmez: kare kabul edilir, motor atar.
                let audio = matches!(self.effect, Some(RgbEffect::AudioReactive));
                if audio {
                    r.send(RgbMsg::AudioFrame(p.colors));
                }
                Ok(json!({"accepted": audio}))
            }
            Call::LightingIdle(p) => {
                self.set_idle(p.idle);
                ok("Klavye boşta kalma aydınlatması güncellendi.", true)
            }
            Call::FnLock(p) => {
                let path = "/sys/devices/platform/tuxedo_keyboard/fn_lock";
                self.fs.write(path, if p.enabled { "1" } else { "0" }).map_err(hal)?;
                if self.fs.read(path).map_err(hal)? != if p.enabled { "1" } else { "0" } {
                    return Err(RpcError::new(code::HARDWARE, "Fn Lock geri okuması eşleşmedi."));
                }
                ok("Fn Lock sistemden doğrulandı.", true)
            }
            Call::Camera(p) => camera(&self.fs, p.enabled),
            Call::ChargeLimit(_) => Err(RpcError::new(code::UNSUPPORTED, "Bu makinede şarj eşiği arayüzü yok (BAT0 charge_control_end_threshold).")),
            Call::TemperatureTarget(p) => self.start_target(p.cpu, p.gpu),
            Call::TemperatureTargetStop(_) => {
                if self.target_saved.is_none() {
                    return ok("Sıcaklık hedefi kapalı.", true);
                }
                let errors = self.stop_target(false, "kullanıcı");
                if !errors.is_empty() {
                    return ok(format!("Sıcaklık hedefi kapatıldı ama önceki sınırlar tam geri yüklenemedi: {}", errors.join("; ")), false);
                }
                ok("Sıcaklık hedefi kapatıldı; önceki frekans sınırları geri yüklendi.", true)
            }
            Call::Configure(p) => {
                p.document.validate().map_err(|e| RpcError::new(code::INVALID_PARAMS, e.0))?;
                let bytes = serde_json::to_vec_pretty(&p.document).map_err(|e| RpcError::new(code::INTERNAL, e.to_string()))?;
                write_atomic(&self.state_dir.join("policy.json"), &bytes).map_err(|e| RpcError::new(code::HARDWARE, e.to_string()))?;
                self.automation.configure(p.document);
                ok("Profiller ve otomasyon kuralları kaydedildi.", true)
            }
            Call::AutomationPause(_) => {
                let saved = write_atomic(&self.state_dir.join("policy.paused"), b"{\"paused\":true}\n");
                self.automation.pause();
                self.auto_retry = None;
                self.forget_snapshot();
                if let Err(e) = saved {
                    let m = format!("Otomasyon duraklatıldı ama kaydedilemedi; servis yeniden başlarsa tekrar çalışır: {e}");
                    self.note("automation_pause", false, m.clone());
                    return ok(m, false);
                }
                ok("Otomasyon duraklatıldı.", true)
            }
            Call::AutomationResume(_) => {
                let removed = remove_if_present(&self.state_dir.join("policy.paused"));
                self.automation.resume();
                if let Err(e) = removed {
                    let m = format!("Otomasyon yeniden etkin ama kaydedilemedi; servis yeniden başlarsa duraklatılmış açılır: {e}");
                    self.note("automation_resume", false, m.clone());
                    return ok(m, false);
                }
                ok("Otomasyon yeniden etkin.", true)
            }
            Call::SessionRegister(p) => {
                if p.pid != peer.pid as u32 {
                    return Err(RpcError::new(code::UNAUTHORIZED, "pid bağlantının sahibiyle eşleşmiyor."));
                }
                if let Some(owner) = logind_session_of(p.pid) {
                    if !session_matches(&owner, &p.logind_session_id) {
                        return Err(RpcError::new(code::UNAUTHORIZED, "pid bu logind oturumuna ait değil."));
                    }
                }
                self.session = Some(SessionInfo { conn_id, uid: peer.uid, desktop: p.desktop.clone(), id: p.logind_session_id.clone() });
                self.desktop_uid = Some(peer.uid);
                ok(format!("{} oturumu kaydedildi.", p.desktop), true)
            }
            Call::SessionEvent(p) => {
                if self.session.as_ref().is_none_or(|s| s.conn_id != conn_id) {
                    return Err(RpcError::new(code::UNAUTHORIZED, "Önce session_register gerekli."));
                }
                match p.event {
                    SessionEvent::GameStarted { class, .. } => {
                        self.game_reported();
                        self.classes.insert(class);
                    }
                    SessionEvent::GameStopped => {
                        self.game_reported();
                        self.classes.clear();
                    }
                    SessionEvent::Idle { idle } => self.set_idle(idle),
                    SessionEvent::LidClosed { .. } => self.update_rgb_inhibit(),
                }
                Ok(json!({"accepted": true}))
            }
            other => Err(RpcError::new(code::METHOD_NOT_FOUND, format!("{} kontrol iş parçacığında işlenmez", other.name()))),
        }
    }

    fn fan_rpc(&mut self, f: FanSetting) -> Result<Value, RpcError> {
        f.validate().map_err(|e| RpcError::new(code::INVALID_PARAMS, e.0))?;
        if self.target_saved.is_some() {
            self.stop_target(false, "fan komutu");
        }
        // The user's Auto also ends a running stall boost; automation's does not.
        if f == FanSetting::Auto {
            self.stall_boost_until = None;
        }
        self.apply_fan_setting(&f)?;
        self.remember(&ProfileSettings { fan: Some(f.clone()), ..Default::default() });
        self.recheck_active();
        match f {
            FanSetting::Auto if self.fans_held() => ok("Koruma etkin: fanlar tam hızda kalıyor, sonra EC otomatiğine dönecek.", false),
            FanSetting::Auto => ok("Fanlar EC otomatiğinde; mod biti doğrulandı.", true),
            _ => ok("Fan hedefi uygulandı; PWM ve RPM doğrulaması kontrol döngüsünde sürüyor.", false),
        }
    }

    fn require_ac_for_turbo(&self) -> Result<(), RpcError> {
        if self.power.source() == Source::Battery {
            return Err(RpcError::new(code::BUSY, "Turbo yalnız prizde kullanılır."));
        }
        Ok(())
    }

    /// Atomic server-side scenarios (legacy GUI dropped every command after the first).
    fn scenario(&mut self, name: &str) -> Result<Value, RpcError> {
        let preset = match name {
            "quiet" => "quiet",
            "balanced" => "daily_cool",
            "game" => "gaming_cool",
            "turbo" => {
                self.require_ac_for_turbo()?;
                "turbo"
            }
            _ => return Err(RpcError::new(code::INVALID_PARAMS, "Senaryo: quiet, balanced, game, turbo.")),
        };
        let r = self.apply_profile(&presets::thermal_preset(preset).expect("known preset"))?;
        self.active_profile = Some(format!("senaryo:{name}"));
        Ok(r)
    }
}

/// Restores CPU ceilings left by an interrupted temperature target (before baseline).
fn recover_target_journal(cpu: &Cpufreq, state_dir: &Path) {
    let p = state_dir.join("temp-target-recovery.json");
    let Ok(bytes) = std::fs::read(&p) else { return };
    let Ok(map) = serde_json::from_slice::<serde_json::Map<String, Value>>(&bytes) else { return };
    let snapshot: Vec<(String, String)> = map
        .iter()
        .filter(|(k, v)| k.strip_prefix("policy").is_some_and(|n| n.parse::<u32>().is_ok()) && v.as_u64().is_some_and(|f| (1..=10_000_000).contains(&f)))
        .map(|(k, v)| (k.clone(), v.as_u64().unwrap_or(0).to_string()))
        .collect();
    if !snapshot.is_empty() && cpu.restore_max(&snapshot).is_ok() {
        let _ = std::fs::remove_file(p);
        eprintln!("r9td: kesilen sıcaklık hedefinin CPU sınırları geri yüklendi");
    }
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(tmp, path)
}

/// sd-bus nesne yolu etiketi kaçışı: harf/rakam/`_` dışı ve baştaki rakam `_xx` (hex) olur,
/// örn. oturum "2" → `_32`, "c1" → `c1`. `_` kendisi de kaçar (`_5f`).
fn bus_label_escape(id: &str) -> String {
    if id.is_empty() {
        return "_".into();
    }
    let mut out = String::new();
    for (i, b) in id.bytes().enumerate() {
        if b.is_ascii_alphanumeric() && !(i == 0 && b.is_ascii_digit()) {
            out.push(b as char);
        } else {
            out.push_str(&format!("_{b:02x}"));
        }
    }
    out
}

/// `owner` (logind oturum yolu) `id` oturumuna mı ait? Eski `ends_with(id)` "12" ile "2"yi
/// de eşliyordu; artık son yol parçası kaçışlı kimlikle tam eşleşmeli. Boş kimlik (user
/// birimlerinde `XDG_SESSION_ID` yok) eskisi gibi karşılaştırılmaz: kayıt yine polkit +
/// pid-sahipliği ile korunur.
fn session_matches(owner: &str, id: &str) -> bool {
    id.is_empty() || owner.rsplit('/').next() == Some(bus_label_escape(id).as_str())
}

/// D-Bus çağrıları kontrol iş parçacığını en çok bu kadar bekletir.
pub(crate) const DBUS_TIMEOUT: Duration = Duration::from_secs(2);

/// logind session object path of `pid`, if logind answers (bounded by `DBUS_TIMEOUT`).
fn logind_session_of(pid: u32) -> Option<String> {
    let conn = zbus::blocking::connection::Builder::system().ok()?.method_timeout(DBUS_TIMEOUT).build().ok()?;
    let mgr = zbus::blocking::Proxy::new(&conn, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager").ok()?;
    let path: zbus::zvariant::OwnedObjectPath = mgr.call("GetSessionByPID", &(pid,)).ok()?;
    Some(path.to_string())
}

/// Internal FHD/IR camera USB authorisation (port of legacy `features.camera`).
fn camera(fs: &Sysfs, enabled: bool) -> Result<Value, RpcError> {
    const DEV: &str = r9t_hal::CAMERA_USB;
    let id = (fs.read(format!("{DEV}/idVendor")).ok(), fs.read(format!("{DEV}/idProduct")).ok());
    if id != (Some("2b7e".into()), Some("c906".into())) {
        return Err(RpcError::new(code::UNSUPPORTED, "Dahili FHD/IR kamera bulunamadı."));
    }
    let want = if enabled { "1" } else { "0" };
    if fs.read(format!("{DEV}/authorized")).ok().as_deref() == Some(want) {
        return ok("Kamera zaten seçilen durumda.", true);
    }
    if !enabled {
        // Refuse while a /dev/video node of this camera is open.
        let nodes: Vec<String> = fs
            .list("/sys/class/video4linux")
            .into_iter()
            .filter(|v| fs.resolve(format!("/sys/class/video4linux/{v}/device")).is_some_and(|p| p.to_string_lossy().contains("5-1.4")))
            .map(|v| format!("/dev/{v}"))
            .collect();
        for proc_ in fs.list("/proc").into_iter().filter(|p| p.bytes().all(|b| b.is_ascii_digit())) {
            for fd in fs.list(format!("/proc/{proc_}/fd")) {
                if let Ok(t) = std::fs::read_link(fs.path(format!("/proc/{proc_}/fd/{fd}"))) {
                    if nodes.iter().any(|n| t == Path::new(n)) {
                        return Err(RpcError::new(code::BUSY, "Kamera kullanımda; kamerayı kullanan uygulamayı kapatın."));
                    }
                }
            }
        }
    }
    fs.write(format!("{DEV}/authorized"), want).map_err(hal)?;
    std::thread::sleep(Duration::from_millis(300));
    if fs.read(format!("{DEV}/authorized")).ok().as_deref() != Some(want) {
        return Err(RpcError::new(code::HARDWARE, "Kamera durumu doğrulanamadı."));
    }
    ok(if enabled { "FHD/IR kamera etkinleştirildi." } else { "FHD/IR kamera kapatıldı." }, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hal_errors_map_to_rpc_codes() {
        assert_eq!(hal(HalError::Busy("x".into())).code, code::BUSY);
        assert_eq!(hal(HalError::Unsupported("x".into())).code, code::UNSUPPORTED);
        assert_eq!(hal(HalError::Invalid("x".into())).code, code::INVALID_PARAMS);
        assert_eq!(hal(HalError::Verify("x".into())).code, code::HARDWARE);
    }

    #[test]
    fn atomic_write_replaces() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.json");
        write_atomic(&p, b"1").unwrap();
        write_atomic(&p, b"2").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"2");
        assert!(!p.with_extension("tmp").exists());
    }

    // ---------------- senaryo testleri (sahte sysfs, gerçek donanım yok) ----------------

    use crate::sampler::Metrics;
    use crate::history::History;
    use r9t_protocol::policy::AppRule;
    use r9t_protocol::profile::PowerProfile;
    use r9t_protocol::rpc::ConfigureParams;
    use r9t_protocol::rpc::{Empty, EnabledParams, PresetParams, RgbFrameParams, ScenarioParams, SessionEventParams};
    use std::sync::atomic::AtomicBool;

    const FAN: &str = "sys/module/r9t_fan";
    const POLICY: &str = "sys/devices/system/cpu/cpufreq";
    const STATUS_LINE: &str = "mode=0 cpu_target=100 gpu_target=100 cpu_rpm=3200 gpu_rpm=3230 cpu_temp=60 gpu_temp=55 \
                               mode_byte=160 cpu_pwm=106 gpu_pwm=106 lease_ms=0 error=0 thermal=0";

    fn put(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, content).unwrap();
    }

    struct Rig {
        dir: tempfile::TempDir,
        c: Control,
        shared: Arc<Shared>,
        audit: Arc<Mutex<Audit>>,
    }

    impl Rig {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let r = dir.path();
            put(r, &format!("{FAN}/version"), "0.3.0");
            put(r, &format!("{FAN}/parameters/status"), STATUS_LINE);
            put(r, &format!("{FAN}/parameters/control"), "init");
            put(r, &format!("{FAN}/parameters/min_duty"), "25");
            put(r, &format!("{FAN}/parameters/allow_low_duty"), "0");
            for i in 0..2 {
                let d = format!("{POLICY}/policy{i}");
                put(r, &format!("{d}/scaling_driver"), "amd-pstate-epp");
                put(r, &format!("{d}/amd_pstate_max_freq"), "5386028");
                put(r, &format!("{d}/cpuinfo_max_freq"), "5386028");
                put(r, &format!("{d}/scaling_min_freq"), "421798");
                put(r, &format!("{d}/scaling_max_freq"), "4000000");
                put(r, &format!("{d}/boost"), "1");
                put(r, &format!("{d}/energy_performance_preference"), "balance_performance");
                put(r, &format!("{d}/energy_performance_available_preferences"), "default performance balance_performance balance_power power");
            }
            let state = dir.path().join("state");
            std::fs::create_dir_all(&state).unwrap();
            let shared = Arc::new(Shared {
                live: Default::default(),
                history: Mutex::new(History::default()),
                metrics: Metrics::default(),
                stop: AtomicBool::new(false),
                owns_fans: AtomicBool::new(false),
            });
            let audit = Arc::new(Mutex::new(Audit::new(None)));
            // NVML ön kontrolü hep başarısız: gerçek GPU'ya ve kendi exe'mizi çalıştırmaya yok.
            let (c, _h, _rx) =
                Control::start_with(shared.clone(), Sysfs::new(dir.path()), &state, audit.clone(), Ppd::none(), Box::new(|| false)).unwrap();
            Self { dir, c, shared, audit }
        }

        fn control_file(&self) -> String {
            std::fs::read_to_string(self.dir.path().join(format!("{FAN}/parameters/control"))).unwrap()
        }

        /// Sahte `control` dosyasını sentinel'e çevirir; sonraki yazma görünür olur.
        fn clear_control(&self) {
            put(self.dir.path(), &format!("{FAN}/parameters/control"), "sentinel");
        }

        fn temps(&self, cpu: Option<f32>, gpu: Option<f32>, at: Instant) {
            let mut l = self.shared.live.write().unwrap();
            l.cpu_ec_c.set(cpu, at);
            l.gpu_ec_c.set(gpu, at);
        }

        fn cpu_max(&self) -> Vec<String> {
            (0..2).map(|i| std::fs::read_to_string(self.dir.path().join(format!("{POLICY}/policy{i}/scaling_max_freq"))).unwrap().trim().to_owned()).collect()
        }
    }

    fn peer() -> Peer {
        Peer { uid: 1000, gid: 1000, pid: 1, start: None }
    }

    /// 1: bir EC sensörü null + CPU 95 °C → Boost bir kez yazılır, aynı Boost yenilenmez.
    #[test]
    fn one_null_sensor_with_hot_cpu_writes_boost_once() {
        let mut r = Rig::new();
        let t0 = Instant::now();
        r.temps(Some(95.0), None, t0);
        r.c.control_step(t0);
        assert_eq!(r.control_file(), "boost");
        r.clear_control();
        // RENEW geçti, örnek hâlâ taze ama GPU null: aynı Boost yeniden yazılmaz.
        r.c.control_step(t0 + RENEW + Duration::from_millis(500));
        assert_eq!(r.control_file(), "sentinel", "bayat/eksik örnek kira yenilemez");
    }

    /// 2: taze örnekle Boost yenilenir; bayat örnekle (RENEW sonrası) yenilenmez.
    #[test]
    fn stale_sample_never_renews_lease() {
        let mut r = Rig::new();
        let t0 = Instant::now();
        r.temps(Some(60.0), Some(50.0), t0);
        r.c.authority.set_mode(Mode::Boost);
        r.c.control_step(t0);
        assert_eq!(r.control_file(), "boost");
        r.clear_control();
        // write_fan gerçek Instant::now() damgalar; payı bırak.
        r.c.control_step(t0 + RENEW + Duration::from_millis(500));
        assert_eq!(r.control_file(), "boost", "taze örnek 3 sn'de yeniler");
        r.clear_control();
        // Örnek 6 sn eski (FRESH_MS=5 sn): sıcaklıklar None görünür.
        r.c.control_step(t0 + RENEW + Duration::from_secs(6));
        assert_eq!(r.control_file(), "sentinel", "bayat örnek kira yenilemez");
    }

    /// 3: -ERANGE (rpm None, `at` taze) 10 sn → Boost, 10 sn daha → Auto.
    #[test]
    fn status_erange_boosts_then_auto() {
        let mut r = Rig::new();
        let t0 = Instant::now();
        r.temps(Some(60.0), Some(50.0), t0);
        r.c.authority.set_mode(Mode::Manual { cpu: 50, gpu: 50 });
        r.c.control_step(t0);
        assert_eq!(r.control_file(), "manual 50 50");
        let tick = |r: &mut Rig, n: u64| {
            let t = t0 + Duration::from_secs(n);
            let mut l = r.shared.live.write().unwrap();
            l.cpu_duty.set(Some(50), t);
            l.gpu_duty.set(Some(50), t);
            l.cpu_rpm.set(None, t);
            l.gpu_rpm.set(None, t);
            drop(l);
            r.c.check_stall(t);
        };
        for n in 0..10 {
            tick(&mut r, n);
            assert!(r.c.stall_boost_until.is_none(), "{n}. sn: henüz yükseltme yok");
        }
        tick(&mut r, 10);
        assert!(r.c.stall_boost_until.is_some());
        assert_eq!(r.control_file(), "boost");
        for n in 11..20 {
            tick(&mut r, n);
            assert_ne!(r.control_file(), "auto");
        }
        tick(&mut r, 20);
        assert_eq!(r.control_file(), "auto");
        assert!(matches!(r.c.authority.mode, Mode::Auto));
        assert!(r.c.stall_boost_until.is_none());
    }

    /// Duty artınca fan yetişene kadar (SPINUP) düşük RPM durma sayılmaz; sonra sayılır.
    #[test]
    fn spin_up_is_not_a_stall_but_a_real_stall_is() {
        let mut r = Rig::new();
        let t0 = Instant::now();
        r.temps(Some(60.0), Some(50.0), t0);
        r.c.authority.set_mode(Mode::Manual { cpu: 100, gpu: 100 });
        r.c.control_step(t0);
        assert_eq!(r.control_file(), "manual 100 100");
        let tick = |r: &mut Rig, ms: u64, rpm: u32| {
            let t = t0 + Duration::from_millis(ms);
            let mut l = r.shared.live.write().unwrap();
            l.cpu_duty.set(Some(100), t);
            l.gpu_duty.set(Some(100), t);
            l.cpu_rpm.set(Some(rpm), t);
            l.gpu_rpm.set(Some(rpm), t);
            drop(l);
            r.c.check_stall(t);
        };
        // EC otomatiğindeki ~2900 RPM'den %100'e dönüş: iki düşük örnek ama SPINUP içinde.
        tick(&mut r, 1000, 1500);
        tick(&mut r, 4000, 2000);
        assert!(r.c.stall_boost_until.is_none(), "dönüş sırasında yanlış alarm yok");
        // Fan gerçekten durmuşsa SPINUP'tan sonra iki örnekte yakalanır.
        tick(&mut r, 7000, 400);
        tick(&mut r, 10000, 400);
        assert!(r.c.stall_boost_until.is_some(), "gerçek durma yakalandı");
    }

    /// 4: çalışan hedefin üstüne yeni hedef orijinal CPU tavanlarını korur.
    #[test]
    fn second_target_keeps_original_cpu_ceilings() {
        let mut r = Rig::new();
        let now = Instant::now();
        r.temps(Some(60.0), Some(50.0), now);
        r.c.start_target(70, 65).unwrap();
        assert_eq!(r.cpu_max(), ["4000000", "4000000"]);
        // Hedefin düşürdüğü tavanı taklit et.
        r.c.cpu.set_max_mhz(2000).unwrap();
        r.temps(Some(60.0), Some(50.0), Instant::now());
        r.c.start_target(75, 70).unwrap();
        let saved = r.c.target_saved.as_ref().expect("yeni hedef çalışıyor");
        assert!(saved.cpu.iter().all(|(_, v)| v == "4000000"), "kayıtlı tavan orijinal: {:?}", saved.cpu);
        r.c.cpu.set_max_mhz(2500).unwrap();
        r.c.handle(Call::TemperatureTargetStop(Empty {}), &peer(), 1).unwrap();
        assert!(r.c.target_saved.is_none());
        assert_eq!(r.cpu_max(), ["4000000", "4000000"], "durdurunca hedef öncesi tavan");
    }

    /// 5: hedef çalışırken stall Auto hedefi bırakır, tavanlar geri gelir.
    #[test]
    fn stall_auto_releases_running_target() {
        let mut r = Rig::new();
        let now = Instant::now();
        r.temps(Some(60.0), Some(50.0), now);
        r.c.start_target(70, 65).unwrap();
        r.c.cpu.set_max_mhz(2000).unwrap();
        assert!(r.c.target_saved.is_some());
        let t0 = now;
        for n in [0u64, 10, 20] {
            let t = t0 + Duration::from_secs(n);
            let mut l = r.shared.live.write().unwrap();
            l.cpu_duty.set(Some(50), t);
            l.gpu_duty.set(Some(50), t);
            l.cpu_rpm.set(None, t);
            l.gpu_rpm.set(None, t);
            drop(l);
            r.c.check_stall(t);
        }
        assert!(r.c.target_saved.is_none(), "hedef bırakıldı");
        assert!(matches!(r.c.authority.mode, Mode::Auto));
        assert_eq!(r.cpu_max(), ["4000000", "4000000"], "tavanlar geri yüklendi");
        assert_eq!(r.control_file(), "auto");
    }

    impl Rig {
        fn boost(&self) -> Vec<String> {
            (0..2).map(|i| std::fs::read_to_string(self.dir.path().join(format!("{POLICY}/policy{i}/boost"))).unwrap().trim().to_owned()).collect()
        }

        /// power-profiles-daemon'un dengeli/performans yazımı.
        fn ppd_writes_boost(&self) {
            for i in 0..2 {
                put(self.dir.path(), &format!("{POLICY}/policy{i}/boost"), "1");
            }
        }

        fn boost_notes(&self) -> usize {
            self.audit.lock().unwrap().latest(100).into_iter().filter(|e| e.method == "cpu_boost").count()
        }
    }

    /// Kapalı istenen boost dışarıdan açılınca geri kapanır; kayıt sel olmaz.
    #[test]
    fn foreign_boost_is_turned_off_again() {
        let mut r = Rig::new();
        r.c.handle(Call::Boost(EnabledParams { enabled: false }), &peer(), 1).unwrap();
        let t0 = Instant::now();
        for n in 0..5 {
            r.ppd_writes_boost();
            r.c.check_foreign_boost(t0 + Duration::from_secs(n * 2));
            assert_eq!(r.boost(), ["0", "0"]);
        }
        assert_eq!(r.boost_notes(), 1);
        // Yalnız bir politika açılmışsa da (karışık durum) kapanır.
        put(r.dir.path(), &format!("{POLICY}/policy1/boost"), "1");
        r.c.check_foreign_boost(t0 + FOREIGN_NOTE_EVERY);
        assert_eq!(r.boost(), ["0", "0"]);
        assert_eq!(r.boost_notes(), 2);
    }

    /// Açık istenmişse ya da hiç istenmemişse boost'a karışılmaz.
    #[test]
    fn boost_is_left_alone_unless_requested_off() {
        let mut r = Rig::new();
        r.c.check_foreign_boost(Instant::now());
        assert_eq!(r.boost(), ["1", "1"], "istek yok");
        r.c.handle(Call::Boost(EnabledParams { enabled: true }), &peer(), 1).unwrap();
        r.c.cpu.set_boost(false).unwrap();
        r.c.check_foreign_boost(Instant::now());
        assert_eq!(r.boost(), ["0", "0"], "dışarıdan kapatma korunur");
        assert_eq!(r.boost_notes(), 0);
    }

    /// Yalnız güç profili ya da boost değişince eksik ayarlar son istekten tamamlanır.
    #[test]
    fn partial_requests_keep_boost_off_and_ceiling() {
        let mut r = Rig::new();
        let both = ProfileSettings { boost_enabled: Some(false), cpu_max_mhz: Some(3500), ..Default::default() };
        r.c.apply_profile(&both).unwrap();
        let power = ProfileSettings { power_profile: Some(PowerProfile::Balanced), ..Default::default() };
        let full = r.c.with_dependents(&power);
        assert_eq!((full.boost_enabled, full.cpu_max_mhz), (Some(false), Some(3500)));
        // Boost değişimi tavan beklentisini tazeler: sürücü kırpması yabancı yazma sayılmaz.
        for i in 0..2 {
            put(r.dir.path(), &format!("{POLICY}/policy{i}/scaling_max_freq"), "2400000");
        }
        r.c.handle(Call::Boost(EnabledParams { enabled: true }), &peer(), 1).unwrap();
        assert_eq!(r.cpu_max(), ["3500000", "3500000"]);
        r.c.check_foreign_cpu_writes(Instant::now());
        assert!(!r.audit.lock().unwrap().latest(100).iter().any(|e| e.method == "cpu_limit"));
    }

    /// "Dengeli" senaryosu: boost kapalı, GPU sınırsız.
    #[test]
    fn balanced_scenario_is_boost_off_with_free_gpu() {
        let s = presets::thermal_preset("daily_cool").unwrap();
        assert_eq!((s.boost_enabled, s.gpu_max_mhz), (Some(false), Some(0)));
    }

    /// Boost'u kapalı her mod dış yazmaya karşı korunur; açık olanlara karışılmaz.
    #[test]
    fn every_mode_keeps_its_boost_choice() {
        for p in &presets::THERMAL_PRESETS {
            let mut r = Rig::new();
            let want = presets::thermal_preset(p.key).unwrap().boost_enabled;
            r.c.desired.boost_enabled = want;
            r.c.cpu.set_boost(false).unwrap();
            r.ppd_writes_boost();
            r.c.check_foreign_boost(Instant::now());
            let expected = if want == Some(false) { "0" } else { "1" };
            assert_eq!(r.boost(), [expected, expected], "{}", p.key);
            r.c.cpu.set_boost(false).unwrap();
            r.c.check_foreign_boost(Instant::now());
            assert_eq!(r.boost(), ["0", "0"], "{}: açma dayatılmaz", p.key);
        }
    }

    /// Açılışta yalnız ayarlar saklı: mod onlardan tanınır.
    #[test]
    fn active_mode_is_recognised_from_settings() {
        let doc = PolicyDocument::default();
        for p in &presets::THERMAL_PRESETS {
            let s = presets::thermal_preset(p.key).unwrap();
            assert_eq!(matching_profile(&s, &doc).as_deref(), Some(p.key));
        }
        assert_eq!(matching_profile(&ProfileSettings::default(), &doc), None);
    }

    /// Tek ayar değişince artık doğru olmayan mod adı düşer, geri alınınca döner.
    #[test]
    fn single_change_drops_the_mode_and_undo_brings_it_back() {
        let mut r = Rig::new();
        r.c.desired = presets::thermal_preset("daily_cool").unwrap();
        r.c.active_profile = Some("senaryo:balanced".into());
        r.c.recheck_active();
        assert_eq!(r.c.active_profile.as_deref(), Some("senaryo:balanced"));
        r.c.handle(Call::Boost(EnabledParams { enabled: true }), &peer(), 1).unwrap();
        assert_eq!(r.c.active_profile, None);
        r.c.handle(Call::Boost(EnabledParams { enabled: false }), &peer(), 1).unwrap();
        assert_eq!(r.c.active_profile.as_deref(), Some("daily_cool"));
    }

    /// Turbo pilde hem mod hem senaryo olarak reddedilir ve hiçbir şey yazılmaz.
    #[test]
    fn turbo_is_refused_on_battery() {
        let mut r = Rig::new();
        put(r.dir.path(), "sys/class/power_supply/AC0/type", "Mains");
        put(r.dir.path(), "sys/class/power_supply/AC0/online", "0");
        r.c.cpu.set_boost(false).unwrap();
        let preset = Call::ThermalPreset(PresetParams { preset: "turbo".into() });
        let scenario = Call::Scenario(ScenarioParams { name: "turbo".into() });
        for call in [preset, scenario] {
            let e = r.c.handle(call, &peer(), 1).unwrap_err();
            assert_eq!((e.code, e.message.as_str()), (code::BUSY, "Turbo yalnız prizde kullanılır."));
        }
        assert_eq!(r.boost(), ["0", "0"]);
        assert_eq!(r.cpu_max(), ["4000000", "4000000"]);
        assert!(r.c.desired.is_empty() && r.c.active_profile.is_none());
    }

    /// 7: RgbFrame yalnız kayıtlı oturumun bağlantısından kabul edilir.
    #[test]
    fn rgb_frame_requires_registered_session_conn() {
        let mut r = Rig::new();
        let frame = || Call::RgbFrame(RgbFrameParams { colors: vec![[0, 0, 0]; r9t_hal::rgb::CHANNELS] });
        assert_eq!(r.c.handle(frame(), &peer(), 7).unwrap_err().code, code::UNAUTHORIZED, "oturum yok");
        r.c.session = Some(SessionInfo { conn_id: 7, uid: 1000, desktop: "x".into(), id: "1".into() });
        assert_eq!(r.c.handle(frame(), &peer(), 8).unwrap_err().code, code::UNAUTHORIZED, "başka bağlantı");
        // Doğru bağlantı denetimi geçer; sahte sysfs'te RGB olmadığından UNSUPPORTED döner.
        assert_eq!(r.c.handle(frame(), &peer(), 7).unwrap_err().code, code::UNSUPPORTED);
    }

    #[test]
    fn rgb_frame_reports_when_another_effect_replaced_audio() {
        let mut r = Rig::new();
        let leds = tempfile::tempdir().unwrap();
        for i in 0..r9t_hal::rgb::CHANNELS {
            let led = if i == 0 { "rgb:kbd_backlight".to_owned() } else { format!("rgb:kbd_backlight_{i}") };
            for (file, value) in [("multi_intensity", "0 0 0"), ("multi_index", "red green blue"), ("multi_max_intensity", "255 255 255"), ("max_brightness", "50"), ("brightness", "8")] {
                put(leds.path(), &format!("sys/class/leds/{led}/{file}"), value);
            }
        }
        let hal = Arc::new(Rgb::discover(Sysfs::new(leds.path())).unwrap());
        r.c.rgb = Some(RgbEngine::start(hal.clone(), rgb::solid([1, 1, 1])));
        r.c.rgb_hal = Some(hal);
        r.c.session = Some(SessionInfo { conn_id: 7, uid: 1000, desktop: "x".into(), id: "1".into() });
        let accepted = |c: &mut Control| c.handle(Call::RgbFrame(RgbFrameParams { colors: rgb::solid([9, 9, 9]) }), &peer(), 7).unwrap()["accepted"].clone();
        let effect = |c: &mut Control, effect| {
            c.handle(Call::RgbEffect(r9t_protocol::rpc::RgbEffectParams { effect }), &peer(), 7).unwrap();
        };
        assert_eq!(accepted(&mut r.c), false);
        effect(&mut r.c, RgbEffect::AudioReactive);
        assert_eq!(accepted(&mut r.c), true);
        // Boşta kalma ışığı söndürür ama efekti değiştirmez.
        r.c.set_idle(true);
        assert_eq!(accepted(&mut r.c), true);
        r.c.set_idle(false);
        effect(&mut r.c, RgbEffect::ThermalGradient);
        assert_eq!(accepted(&mut r.c), false);
        effect(&mut r.c, RgbEffect::AudioReactive);
        r.c.apply_rgb(rgb::solid([2, 2, 2]), 50).unwrap();
        assert_eq!(accepted(&mut r.c), false);
    }

    const KBD: &str = "sys/class/leds/rgb:kbd_backlight";

    impl Rig {
        /// A rig with a 126-LED keyboard, started over an empty state directory.
        fn with_keyboard() -> Self {
            let mut r = Self::new();
            for i in 0..r9t_hal::rgb::CHANNELS {
                let led = if i == 0 { KBD.to_owned() } else { format!("{KBD}_{i}") };
                for (file, value) in [("multi_intensity", "0 0 0"), ("multi_index", "red green blue"), ("multi_max_intensity", "255 255 255"), ("max_brightness", "50"), ("brightness", "20")] {
                    put(r.dir.path(), &format!("{led}/{file}"), value);
                }
            }
            r.restart();
            r
        }

        /// A new daemon over the same files (start-up steps included).
        fn restart(&mut self) {
            if let Some(mut e) = self.c.rgb.take() {
                e.stop();
            }
            let state = self.dir.path().join("state");
            let (c, _h, _rx) =
                Control::start_with(self.shared.clone(), Sysfs::new(self.dir.path()), &state, self.audit.clone(), Ppd::none(), Box::new(|| false)).unwrap();
            self.c = c;
            self.c.startup();
        }

        fn call(&mut self, call: Call) -> Value {
            self.c.handle(call, &peer(), 1).unwrap()
        }

        fn brightness(&self) -> String {
            std::fs::read_to_string(self.dir.path().join(format!("{KBD}/brightness"))).unwrap()
        }

        fn state(&self, name: &str) -> PathBuf {
            self.dir.path().join("state").join(name)
        }

        fn snapshot_locked(&self) -> Option<u32> {
            self.shared.live.read().unwrap().snapshot(Instant::now(), 0).gpu.locked_clock_mhz.value
        }

        fn shown_effect(&self) -> Option<RgbEffect> {
            self.shared.live.read().unwrap().rgb_effect.clone()
        }
    }

    fn effect(effect: RgbEffect) -> Call {
        Call::RgbEffect(r9t_protocol::rpc::RgbEffectParams { effect })
    }

    #[test]
    fn snapshot_reports_the_applied_gpu_ceiling() {
        let mut r = Rig::new();
        r.c.publish();
        assert_eq!(r.snapshot_locked(), Some(0), "no ceiling");
        r.c.gpu.requested = Some(2100);
        r.c.publish();
        assert_eq!(r.snapshot_locked(), Some(2100));
        r.c.gpu.requested = None;
        std::fs::write(r.state("gpu-clock-owned"), "2100").unwrap();
        r.c.publish();
        assert_eq!(r.snapshot_locked(), None, "an old lock that could not be reset is unknown");
    }

    #[test]
    fn failed_automation_is_not_shown_as_active() {
        let mut r = Rig::new();
        let mut doc = PolicyDocument::default();
        // Ppd::none: a power profile cannot be applied.
        doc.profiles.insert("Bozuk".into(), ProfileSettings { power_profile: Some(PowerProfile::Balanced), ..Default::default() });
        doc.profiles.insert("Saglam".into(), ProfileSettings { boost_enabled: Some(false), ..Default::default() });
        doc.automation.startup = Some("Bozuk".into());
        r.c.automation.configure(doc.clone());
        r.c.run_automation(Instant::now());
        assert_eq!(r.c.active_profile, None);
        doc.automation.startup = Some("Saglam".into());
        r.c.automation.configure(doc);
        r.c.run_automation(Instant::now());
        assert_eq!(r.c.active_profile.as_deref(), Some("Saglam"));
    }

    #[test]
    fn fan_fallback_clears_only_a_mode_with_its_own_fan() {
        let mut r = Rig::new();
        let mut doc = PolicyDocument::default();
        let fanless = ProfileSettings { boost_enabled: Some(false), ..Default::default() };
        let manual = ProfileSettings { fan: Some(FanSetting::Manual { cpu: 50, gpu: 50 }), ..fanless.clone() };
        doc.profiles.insert("Fanli".into(), manual.clone());
        doc.profiles.insert("Fansiz".into(), fanless);
        r.c.automation.configure(doc);
        let stale = |r: &mut Rig| {
            r.c.authority.set_mode(Mode::Curve { curve: FanCurve::linear(&[[45, 60], [85, 100]]), smoothers: None });
            let t0 = Instant::now();
            r.c.control_step(t0);
            r.c.control_step(t0 + Duration::from_secs(11));
            assert!(matches!(r.c.authority.mode, Mode::Auto));
        };
        r.c.apply_profile(&manual).unwrap();
        r.c.active_profile = Some("Fanli".into());
        stale(&mut r);
        assert_eq!(r.c.active_profile, None);
        assert_eq!(r.c.desired.fan, manual.fan, "desired is kept");
        r.c.recheck_active();
        assert_ne!(r.c.active_profile.as_deref(), Some("Fanli"), "a later change does not bring it back");
        r.c.active_profile = Some("Fansiz".into());
        stale(&mut r);
        assert_eq!(r.c.active_profile.as_deref(), Some("Fansiz"));
        // Settings that match a fan mode stay unshown until a fan setting is applied again.
        r.c.desired = presets::thermal_preset("turbo").unwrap();
        assert_eq!(r.c.match_desired(), None);
        r.c.set_mode(Mode::Boost).unwrap();
        assert_eq!(r.c.match_desired().as_deref(), Some("turbo"));
    }

    #[test]
    fn stall_auto_clears_the_shown_fan_mode() {
        let mut r = Rig::new();
        r.c.authority.set_mode(Mode::Boost);
        r.c.last_cmd = Some(FanCommand::Boost);
        r.c.active_profile = Some("turbo".into());
        let t0 = Instant::now();
        for n in [0u64, 10, 20] {
            let t = t0 + Duration::from_secs(n);
            let mut l = r.shared.live.write().unwrap();
            l.cpu_rpm.set(None, t);
            l.gpu_rpm.set(None, t);
            drop(l);
            r.c.check_stall(t);
        }
        assert!(matches!(r.c.authority.mode, Mode::Auto));
        assert_eq!(r.c.active_profile, None);
    }

    /// `Ppd::none`: the power profile cannot be restored, so the mode the saved settings
    /// describe is not in force.
    #[test]
    fn failed_start_up_restore_shows_no_mode() {
        let mut r = Rig::new();
        let saved = presets::thermal_preset("daily_cool").unwrap();
        assert!(matching_profile(&saved, &PolicyDocument::default()).is_some());
        std::fs::write(r.state(LAST), serde_json::to_vec(&saved).unwrap()).unwrap();
        r.restart();
        assert_eq!(r.c.active_profile, None);
        assert!(r.audit.lock().unwrap().latest(100).iter().any(|e| e.method == "restore" && !e.ok));
    }

    #[test]
    fn keyboard_brightness_survives_exit_while_idle_and_restart() {
        let mut r = Rig::with_keyboard();
        r.c.set_idle(true);
        assert_eq!(r.brightness(), "0");
        r.c.shutdown();
        assert_eq!(r.brightness(), "20");
        r.call(Call::RgbBrightness(r9t_protocol::rpc::BrightnessParams { brightness: 80 }));
        put(r.dir.path(), &format!("{KBD}/brightness"), "0");
        r.restart();
        assert_eq!(r.brightness(), "40", "brightness alone is restored");
    }

    #[test]
    fn keyboard_effect_survives_restart_until_a_colour_replaces_it() {
        let mut r = Rig::with_keyboard();
        let wave = RgbEffect::Wave { speed: 7, use_map: true };
        r.call(Call::Rgb(r9t_protocol::rpc::RgbParams { rgb: [1, 2, 3], brightness: 40 }));
        r.call(effect(wave.clone()));
        assert_eq!(r.shown_effect(), Some(wave.clone()));
        r.restart();
        assert_eq!(r.shown_effect(), Some(wave.clone()));
        assert!(r.state(EFFECT).exists());
        r.call(Call::Rgb(r9t_protocol::rpc::RgbParams { rgb: [1, 2, 3], brightness: 40 }));
        assert_eq!(r.shown_effect(), None);
        assert!(!r.state(EFFECT).exists());
        for replacing in [
            Call::RgbMap(r9t_protocol::rpc::RgbMapParams { colors: rgb::solid([4, 4, 4]), brightness: 40 }),
            Call::Profile(r9t_protocol::rpc::ProfileParams { settings: ProfileSettings { rgb: Some([5, 5, 5]), brightness: Some(40), ..Default::default() } }),
            effect(RgbEffect::Static),
            effect(RgbEffect::AudioReactive),
        ] {
            r.call(effect(RgbEffect::ThermalGradient));
            assert!(r.state(EFFECT).exists());
            r.call(replacing);
            assert!(!r.state(EFFECT).exists());
        }
        assert_eq!(r.shown_effect(), Some(RgbEffect::AudioReactive));
        r.restart();
        assert_eq!(r.shown_effect(), None, "audio needs the session");
    }

    #[test]
    fn target_stop_reports_what_it_could_not_restore() {
        let mut r = Rig::new();
        r.temps(Some(60.0), Some(50.0), Instant::now());
        r.c.start_target(70, 65).unwrap();
        std::fs::remove_file(r.dir.path().join(format!("{POLICY}/policy1/cpuinfo_max_freq"))).unwrap();
        let v = r.c.handle(Call::TemperatureTargetStop(Empty {}), &peer(), 1).unwrap();
        assert_eq!(v["verified"], false);
        assert!(v["message"].as_str().unwrap().contains("tam geri yüklenemedi"), "{v}");
    }

    #[test]
    fn automation_pause_reports_a_failed_save() {
        let mut r = Rig::new();
        std::fs::create_dir(r.state("policy.paused")).unwrap();
        for call in [Call::AutomationPause(Empty {}), Call::AutomationResume(Empty {})] {
            let v = r.c.handle(call, &peer(), 1).unwrap();
            assert_eq!(v["verified"], false, "{v}");
        }
    }

    // ---------------- restart, retries, release, battery ----------------

    impl Rig {
        fn ac(&self, online: &str) {
            put(self.dir.path(), "sys/class/power_supply/AC0/type", "Mains");
            put(self.dir.path(), "sys/class/power_supply/AC0/online", online);
        }

        /// power-profiles-daemon comes up (with `balanced`).
        fn ppd_up(&mut self) -> power::FakePpd {
            let state = power::FakePpd::new(Mutex::new(Some("balanced".into())));
            self.c.ppd = Ppd::fake(state.clone());
            state
        }

        /// A dGPU whose clock reset works (the rig's NVML never becomes ready).
        fn fake_gpu(&mut self) {
            let gpu = AnyGpu(Box::new(r9t_hal::gpu::fake::FakeGpu::default()));
            self.c.gpu = GpuClocks::new(gpu, &self.dir.path().join("state"));
        }

        /// A rule "class:game" with `profile`, and a registered session.
        fn game_rule(&mut self, profile: ProfileSettings) {
            self.fake_gpu();
            let mut doc = PolicyDocument::default();
            doc.profiles.insert("Oyun".into(), profile);
            doc.automation.apps = vec![AppRule { executable: "class:game".into(), profile: "Oyun".into() }];
            self.call(Call::Configure(ConfigureParams { document: doc }));
            self.register();
        }

        fn register(&mut self) {
            // No uid: the executable scan stays off.
            self.c.session = Some(SessionInfo { conn_id: 1, uid: 1000, desktop: "x".into(), id: "1".into() });
        }

        fn game(&mut self, running: bool) {
            let event = if running { SessionEvent::GameStarted { executable: "/g".into(), class: "game".into() } } else { SessionEvent::GameStopped };
            self.call(Call::SessionEvent(SessionEventParams { event }));
        }

        fn saved(&self) -> Option<Value> {
            serde_json::from_slice(&std::fs::read(self.state(restore::SNAPSHOT)).ok()?).ok()
        }

        fn notes(&self, method: &str) -> usize {
            self.audit.lock().unwrap().latest(200).into_iter().filter(|e| e.method == method).count()
        }
    }

    fn limits(boost: bool, mhz: u32, fan: FanSetting) -> ProfileSettings {
        ProfileSettings { boost_enabled: Some(boost), cpu_max_mhz: Some(mhz), fan: Some(fan), ..Default::default() }
    }

    fn before_game() -> ProfileSettings {
        ProfileSettings { gpu_max_mhz: Some(0), ..limits(true, 4500, FanSetting::Manual { cpu: 40, gpu: 40 }) }
    }

    fn in_game() -> ProfileSettings {
        limits(false, 3000, FanSetting::Boost)
    }

    /// A game under way when the daemon restarts.
    fn restarted_in_game() -> Rig {
        let mut r = Rig::new();
        r.fake_gpu();
        r.c.apply_profile(&before_game()).unwrap();
        r.game_rule(in_game());
        r.game(true);
        r.c.run_automation(Instant::now());
        assert_eq!(r.c.desired, ProfileSettings { gpu_max_mhz: Some(0), ..in_game() });
        r.restart();
        r.fake_gpu();
        r.register();
        r
    }

    fn secs(n: u64) -> Instant {
        Instant::now() + Duration::from_secs(n)
    }

    #[test]
    fn app_rule_snapshot_survives_a_restart() {
        let mut r = restarted_in_game();
        let file = r.saved().expect("snapshot on disk");
        r.c.run_automation(secs(0));
        assert_eq!(r.saved().as_ref(), Some(&file), "waits for the session");
        r.game(true);
        r.c.run_automation(secs(4));
        assert_eq!(r.c.active_profile.as_deref(), Some("Oyun"));
        assert_eq!(r.saved().as_ref(), Some(&file), "game settings never overwrite it");
        r.game(false);
        r.c.run_automation(secs(5));
        assert_eq!(r.c.desired, before_game());
        assert_eq!(r.cpu_max(), ["4500000", "4500000"]);
        assert_eq!(r.saved(), None);
    }

    #[test]
    fn game_gone_during_the_restart_restores_the_snapshot() {
        let mut r = restarted_in_game();
        r.c.run_automation(secs(0));
        r.game(false);
        r.c.run_automation(secs(4));
        assert_eq!(r.c.desired, before_game());
        assert_eq!(r.saved(), None);
        // Without a session report the wait is bounded.
        let mut r = restarted_in_game();
        r.c.run_automation(secs(0));
        assert!(r.saved().is_some());
        r.c.run_automation(secs(61));
        assert_eq!(r.c.desired, before_game());
    }

    #[test]
    fn game_stopped_without_a_snapshot_does_nothing() {
        let mut r = Rig::new();
        r.fake_gpu();
        r.c.apply_profile(&before_game()).unwrap();
        r.game_rule(in_game());
        r.restart();
        r.register();
        r.game(false);
        r.c.run_automation(secs(0));
        r.c.run_automation(secs(4));
        assert_eq!(r.c.desired, before_game());
        assert_eq!((r.notes("automation"), r.saved()), (0, None));
    }

    #[test]
    fn manual_choice_in_a_game_is_still_undone_and_pause_forgets() {
        let mut r = Rig::new();
        r.fake_gpu();
        r.c.apply_profile(&before_game()).unwrap();
        r.game_rule(in_game());
        r.game(true);
        r.c.run_automation(secs(0));
        r.call(Call::Boost(EnabledParams { enabled: true }));
        assert!(r.saved().is_some());
        r.game(false);
        r.c.run_automation(secs(1));
        assert_eq!(r.c.desired, before_game());
        r.game(true);
        r.c.run_automation(secs(2));
        r.call(Call::AutomationPause(Empty {}));
        assert_eq!(r.saved(), None);
    }

    #[test]
    fn snapshot_holds_requests_not_clamped_or_lowered_readings() {
        let mut r = Rig::new();
        let clamp = |r: &Rig| {
            for i in 0..2 {
                put(r.dir.path(), &format!("{POLICY}/policy{i}/scaling_max_freq"), "2400000");
                put(r.dir.path(), &format!("{POLICY}/policy{i}/boost"), "0");
            }
        };
        assert_eq!(r.c.snapshot_settings().cpu_max_mhz, Some(4000), "never requested: the real ceiling");
        clamp(&r);
        assert_eq!(r.c.snapshot_settings().cpu_max_mhz, Some(0), "clamped reading is no ceiling");
        r.c.desired = limits(false, 3500, FanSetting::Boost);
        r.c.desired.gpu_max_mhz = Some(2100);
        r.c.desired.rgb = Some([1, 2, 3]);
        let s = r.c.snapshot_settings();
        assert_eq!((s.cpu_max_mhz, s.gpu_max_mhz, s.fan), (Some(3500), Some(2100), Some(FanSetting::Boost)));

        let mut r = Rig::new();
        r.temps(Some(60.0), Some(50.0), Instant::now());
        r.c.start_target(70, 65).unwrap();
        r.c.cpu.set_max_mhz(2000).unwrap();
        let s = r.c.snapshot_settings();
        assert_eq!((s.cpu_max_mhz, s.fan), (Some(4000), Some(FanSetting::Auto)));
    }

    #[test]
    fn game_light_is_undone_only_if_the_rule_changed_it() {
        for rule_has_light in [true, false] {
            let mut r = Rig::with_keyboard();
            r.call(Call::Rgb(r9t_protocol::rpc::RgbParams { rgb: [1, 2, 3], brightness: 40 }));
            r.call(effect(RgbEffect::ThermalGradient));
            let light = rule_has_light.then_some(([9, 9, 9], 80));
            r.game_rule(ProfileSettings { boost_enabled: Some(false), rgb: light.map(|l| l.0), brightness: light.map(|l| l.1), ..Default::default() });
            r.game(true);
            r.c.run_automation(secs(0));
            if !rule_has_light {
                r.call(Call::Rgb(r9t_protocol::rpc::RgbParams { rgb: [5, 5, 5], brightness: 60 }));
            }
            r.game(false);
            r.c.run_automation(secs(1));
            let want = if rule_has_light { ([1, 2, 3], 40) } else { ([5, 5, 5], 60) };
            assert_eq!((r.c.desired.rgb, r.c.desired.brightness), (Some(want.0), Some(want.1)));
            assert_eq!(r.shown_effect(), rule_has_light.then_some(RgbEffect::ThermalGradient));
        }
    }

    /// Daily mode saved, daemon started before power-profiles-daemon.
    fn started_without_ppd() -> Rig {
        let mut r = Rig::new();
        let saved = presets::thermal_preset("daily_cool").unwrap();
        std::fs::write(r.state(LAST), serde_json::to_vec(&saved).unwrap()).unwrap();
        r.restart();
        r
    }

    #[test]
    fn late_ppd_does_not_block_the_rest_and_is_retried() {
        let mut r = started_without_ppd();
        assert_eq!((r.boost(), r.cpu_max()), (vec!["0".to_string(); 2], vec!["2400000".to_string(); 2]));
        assert_eq!(r.c.active_profile, None);
        // A single change does not show the mode either.
        r.call(Call::Boost(EnabledParams { enabled: false }));
        assert_eq!(r.c.active_profile, None);
        let ppd = r.ppd_up();
        *ppd.lock().unwrap() = Some("performance".into());
        r.ppd_writes_boost();
        r.c.retry_restore(secs(3));
        assert_eq!(ppd.lock().unwrap().as_deref(), Some("balanced"));
        assert_eq!(r.boost(), ["0", "0"]);
        assert_eq!(r.c.active_profile.as_deref(), Some("daily_cool"));
        r.ppd_writes_boost();
        r.c.check_foreign_boost(Instant::now());
        assert_eq!(r.boost(), ["0", "0"]);
    }

    #[test]
    fn manual_profile_wins_over_the_pending_retry_and_retries_end() {
        let mut r = started_without_ppd();
        let ppd = r.ppd_up();
        r.call(Call::Power(r9t_protocol::rpc::PowerParams { profile: PowerProfile::PowerSaver }));
        r.c.retry_restore(secs(3));
        assert_eq!(ppd.lock().unwrap().as_deref(), Some("power-saver"));
        assert!(r.c.restore_retry.is_none());

        let mut r = started_without_ppd();
        for n in 1..100 {
            r.c.retry_restore(secs(n * 100));
        }
        assert!(r.c.restore_retry.is_none());
        assert_eq!(r.notes("restore"), 2, "first failure and giving up");
        assert_eq!(r.c.active_profile, None);
    }

    #[test]
    fn failed_automation_apply_is_retried_until_replaced_by_hand() {
        let profile = ProfileSettings { power_profile: Some(PowerProfile::Performance), ..Default::default() };
        for manual in [false, true] {
            let mut r = Rig::new();
            r.game_rule(profile.clone());
            r.game(true);
            r.c.run_automation(secs(0));
            for n in 1..4 {
                r.c.retry_automation(secs(n * 100));
            }
            assert_eq!(r.notes("automation"), 1, "no flood");
            if manual {
                r.call(Call::Boost(EnabledParams { enabled: false }));
            }
            let ppd = r.ppd_up();
            r.c.retry_automation(secs(1000));
            let want = if manual { "balanced" } else { "performance" };
            assert_eq!(ppd.lock().unwrap().as_deref(), Some(want));
            assert_eq!(r.c.active_profile.as_deref(), (!manual).then_some("Oyun"));
        }
    }

    #[test]
    fn released_guard_writes_auto_at_once_and_retries() {
        let mut r = Rig::new();
        let t0 = Instant::now();
        r.temps(Some(95.0), Some(50.0), t0);
        r.c.control_step(t0);
        assert_eq!(r.control_file(), "boost");
        let cool = |r: &mut Rig, n: u64| {
            let t = t0 + Duration::from_secs(n);
            r.temps(Some(60.0), Some(50.0), t);
            r.c.control_step(t);
        };
        cool(&mut r, 1);
        // The EC still reports manual control: try again on the next tick.
        put(r.dir.path(), &format!("{FAN}/parameters/status"), &STATUS_LINE.replace("mode=0", "mode=1"));
        cool(&mut r, 12);
        assert_eq!(r.control_file(), "auto");
        r.clear_control();
        cool(&mut r, 13);
        assert_eq!(r.control_file(), "auto", "retried");
        put(r.dir.path(), &format!("{FAN}/parameters/status"), STATUS_LINE);
        cool(&mut r, 14);
        r.clear_control();
        cool(&mut r, 15);
        assert_eq!(r.control_file(), "sentinel", "written once");
        assert_eq!(r.notes("fan"), 1);
    }

    #[test]
    fn choosing_auto_ends_a_stall_boost_but_not_the_guard() {
        let mut r = Rig::new();
        r.c.stall_boost_until = Some(secs(10));
        r.call(Call::Auto(Empty {}));
        assert!(r.c.stall_boost_until.is_none());
        let t = Instant::now();
        r.temps(Some(95.0), Some(50.0), t);
        r.c.control_step(t);
        assert_eq!(r.control_file(), "boost");
    }

    /// Turbo as if chosen on AC.
    fn turbo_on_ac() -> Rig {
        let mut r = Rig::new();
        r.ac("1");
        r.ppd_up();
        r.c.desired = presets::thermal_preset("turbo").unwrap();
        r.c.active_profile = Some("senaryo:turbo".into());
        r
    }

    #[test]
    fn turbo_is_left_when_ac_goes_away() {
        let mut r = turbo_on_ac();
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        // A glitch and an unknown source change nothing.
        for (ms, online) in [(0, "0"), (1000, "1"), (1500, "0"), (3000, "x"), (9000, "x"), (10_000, "0")] {
            r.ac(online);
            r.c.check_turbo_on_battery(at(ms));
            assert_eq!(r.c.active_profile.as_deref(), Some("senaryo:turbo"), "{ms}");
        }
        r.c.check_turbo_on_battery(at(12_000));
        assert_eq!(r.c.active_profile.as_deref(), Some("daily_cool"));
        assert_eq!((r.boost(), r.cpu_max()), (vec!["0".to_string(); 2], vec!["2400000".to_string(); 2]));
        assert_eq!(r.notes("turbo_battery"), 1);
        r.ac("1");
        r.c.check_turbo_on_battery(at(20_000));
        assert_eq!(r.c.active_profile.as_deref(), Some("daily_cool"), "no way back");
    }

    #[test]
    fn a_battery_rule_takes_precedence_over_leaving_turbo() {
        let mut r = turbo_on_ac();
        let mut doc = PolicyDocument::default();
        doc.profiles.insert("Pil".into(), ProfileSettings { boost_enabled: Some(false), ..Default::default() });
        doc.automation.battery = Some("Pil".into());
        r.c.automation.configure(doc);
        r.ac("0");
        r.c.check_turbo_on_battery(secs(0));
        r.c.check_turbo_on_battery(secs(3));
        assert_eq!(r.c.active_profile.as_deref(), Some("senaryo:turbo"));
        r.c.automation.pause();
        r.c.check_turbo_on_battery(secs(4));
        assert_eq!(r.c.active_profile.as_deref(), Some("daily_cool"));
    }

    #[test]
    fn start_up_on_battery_restores_the_daily_mode_instead_of_turbo() {
        let mut r = Rig::new();
        r.ac("0");
        let turbo = presets::thermal_preset("turbo").unwrap();
        std::fs::write(r.state(LAST), serde_json::to_vec(&turbo).unwrap()).unwrap();
        r.restart();
        assert_eq!(r.c.desired, presets::thermal_preset("daily_cool").unwrap());
        assert_eq!(r.boost(), ["0", "0"]);
        assert_eq!(r.notes("turbo_battery"), 1);
    }

    // ---------------- audit regressions ----------------

    fn battery_rule(r: &mut Rig, profile: ProfileSettings) -> PolicyDocument {
        let mut doc = PolicyDocument::default();
        doc.profiles.insert("Pil".into(), profile);
        doc.automation.battery = Some("Pil".into());
        r.call(Call::Configure(ConfigureParams { document: doc.clone() }));
        doc
    }

    #[test]
    fn saving_the_rules_again_keeps_the_pending_retry() {
        let mut r = Rig::new();
        r.ac("0");
        let doc = battery_rule(&mut r, ProfileSettings { power_profile: Some(PowerProfile::PowerSaver), ..Default::default() });
        let t = Instant::now();
        let at = |n| t + Duration::from_secs(n);
        r.c.run_automation(at(0));
        r.c.run_automation(at(4));
        r.call(Call::Configure(ConfigureParams { document: doc }));
        let ppd = r.ppd_up();
        for n in 5..20 {
            r.c.run_automation(at(n));
            r.c.retry_automation(at(n));
        }
        assert_eq!(ppd.lock().unwrap().as_deref(), Some("power-saver"));
        assert_eq!(r.c.active_profile.as_deref(), Some("Pil"));
    }

    #[test]
    fn manual_change_keeps_the_rest_of_a_pending_restore() {
        let mut r = Rig::new();
        r.fake_gpu();
        let ppd = r.ppd_up();
        r.c.apply_profile(&ProfileSettings { power_profile: Some(PowerProfile::Balanced), ..before_game() }).unwrap();
        r.game_rule(ProfileSettings { power_profile: Some(PowerProfile::Performance), ..in_game() });
        r.game(true);
        r.c.run_automation(secs(0));
        *ppd.lock().unwrap() = None; // ppd restarting when the game exits
        r.game(false);
        r.c.run_automation(secs(1));
        assert!(r.c.auto_retry.is_some() && r.saved().is_some());
        r.call(Call::LightingIdle(r9t_protocol::rpc::IdleParams { idle: false }));
        r.call(Call::Boost(EnabledParams { enabled: false }));
        *ppd.lock().unwrap() = Some("performance".into());
        // A temperature target postpones the restore.
        r.temps(Some(60.0), Some(50.0), Instant::now());
        r.c.start_target(70, 65).unwrap();
        r.c.retry_automation(secs(500));
        assert!(r.saved().is_some());
        r.c.stop_target(false, "test");
        r.c.retry_automation(secs(1000));
        assert_eq!(ppd.lock().unwrap().as_deref(), Some("balanced"));
        assert_eq!(r.cpu_max(), ["4500000", "4500000"]);
        assert_eq!(r.c.desired.fan, before_game().fan);
        assert_eq!(r.boost(), ["0", "0"], "the user's boost choice stays");
        assert_eq!(r.saved(), None);
    }

    #[test]
    fn a_battery_rule_cannot_keep_turbo_on_battery_for_ever() {
        for (profile, stays) in [(ProfileSettings { boost_enabled: Some(false), ..Default::default() }, false), (presets::thermal_preset("turbo").unwrap(), true)] {
            let mut r = Rig::new();
            r.fake_gpu();
            r.ppd_up();
            battery_rule(&mut r, profile);
            let t = Instant::now();
            let step = |r: &mut Rig, n: u64| {
                let at = t + Duration::from_secs(n);
                r.c.run_automation(at);
                r.c.check_turbo_on_battery(at);
            };
            r.ac("0");
            for n in 0..6 {
                step(&mut r, n);
            }
            r.ac("1");
            step(&mut r, 6);
            r.call(Call::Scenario(ScenarioParams { name: "turbo".into() }));
            step(&mut r, 7);
            // Too short an outage for the automation to apply its rule again.
            r.ac("0");
            for n in 8..30 {
                step(&mut r, n);
            }
            let want = if stays { "senaryo:turbo" } else { "daily_cool" };
            assert_eq!(r.c.active_profile.as_deref(), Some(want));
        }
    }

    /// `check_stall` once a second with both fans standing still or at `rpm`.
    fn run_fan(r: &mut Rig, t0: Instant, n: u64, duty: u8, rpm: u32) {
        let t = t0 + Duration::from_secs(n);
        let cmd = FanCommand::Manual { cpu: duty, gpu: duty };
        if r.c.last_cmd != Some(cmd) && r.c.stall_boost_until.is_none() {
            let before = r.c.fan_changed_at;
            r.c.write_fan(cmd).unwrap();
            // The test's clock, not the wall clock, stamps the grace.
            if r.c.fan_changed_at != before {
                r.c.fan_changed_at = Some(t);
            }
        }
        let mut l = r.shared.live.write().unwrap();
        l.cpu_duty.set(Some(duty), t);
        l.gpu_duty.set(Some(duty), t);
        l.cpu_rpm.set(Some(rpm), t);
        l.gpu_rpm.set(Some(rpm), t);
        drop(l);
        r.c.check_stall(t);
    }

    #[test]
    fn a_stopped_fan_is_found_while_the_curve_moves() {
        let mut r = Rig::new();
        let t0 = Instant::now();
        for n in 0..20 {
            run_fan(&mut r, t0, n, 60 + (n / 4 % 2) as u8 * 2, 0);
        }
        assert!(r.notes("stall") > 0);
    }

    #[test]
    fn large_and_accumulated_duty_changes_are_not_stalls() {
        let rpm = |duty: u8| u32::from(duty) * 55;
        // A jump up, then down again: RPM follows about 5 s late.
        for steps in [[30u8, 90], [90, 30], [40, 52], [52, 64]] {
            let mut r = Rig::new();
            let t0 = Instant::now();
            for n in 0..10 {
                run_fan(&mut r, t0, n, steps[0], rpm(steps[0]));
            }
            for n in 10..30 {
                run_fan(&mut r, t0, n, steps[1], rpm(if n < 15 { steps[0] } else { steps[1] }));
            }
            assert_eq!(r.notes("stall"), 0, "{steps:?}");
        }
        // Small rises add up to a new grace.
        let mut r = Rig::new();
        r.c.write_fan(FanCommand::Manual { cpu: 40, gpu: 40 }).unwrap();
        r.c.fan_changed_at = None;
        r.c.write_fan(FanCommand::Manual { cpu: 50, gpu: 50 }).unwrap();
        assert!(r.c.fan_changed_at.is_none());
        r.c.write_fan(FanCommand::Manual { cpu: 56, gpu: 56 }).unwrap();
        assert!(r.c.fan_changed_at.is_some());
    }

    #[test]
    fn auto_is_only_stored_while_the_guard_or_a_stall_boost_holds() {
        let mut r = turbo_on_ac();
        let t = Instant::now();
        r.temps(Some(95.0), Some(50.0), t);
        r.c.authority.set_mode(Mode::Boost);
        r.c.control_step(t);
        r.ac("0");
        r.c.check_turbo_on_battery(t);
        r.c.check_turbo_on_battery(t + Duration::from_secs(3));
        assert_eq!(r.control_file(), "boost");
        assert!(matches!(r.c.authority.mode, Mode::Auto));
        assert_eq!(r.call(Call::Auto(Empty {}))["verified"], false);
        assert_eq!(r.control_file(), "boost", "not even the user ends the guard");

        // Automation's Auto leaves a stall boost and its detector alone.
        let mut r = Rig::new();
        r.c.stall_boost_until = Some(secs(10));
        r.c.write_fan(FanCommand::Boost).unwrap();
        r.c.apply_profile(&ProfileSettings { fan: Some(FanSetting::Auto), ..Default::default() }).unwrap();
        assert_eq!(r.control_file(), "boost");
        assert!(r.c.stall_boost_until.is_some());
    }

    #[test]
    fn a_restarting_session_keeps_the_game_for_a_while() {
        let mut r = Rig::new();
        r.c.apply_profile(&ProfileSettings { boost_enabled: Some(true), ..Default::default() }).unwrap();
        r.game_rule(ProfileSettings { boost_enabled: Some(false), ..Default::default() });
        r.game(true);
        r.c.run_automation(secs(0));
        let t = Instant::now();
        r.c.session_closed(1, t);
        r.c.expire_session(t + Duration::from_secs(9));
        r.c.run_automation(secs(1));
        assert_eq!(r.c.desired.boost_enabled, Some(false));
        r.register();
        r.game(true);
        r.c.expire_session(t + Duration::from_secs(60));
        r.c.run_automation(secs(2));
        assert_eq!(r.notes("automation"), 1, "never left the rule");
        // Gone for good: the game counts as closed.
        r.c.session_closed(1, t);
        r.c.expire_session(t + SESSION_GRACE);
        r.c.run_automation(secs(3));
        assert_eq!(r.c.desired.boost_enabled, Some(true));
    }

    #[test]
    fn resume_while_running_cannot_leave_a_stale_snapshot() {
        let mut r = Rig::new();
        r.fake_gpu();
        r.c.apply_profile(&before_game()).unwrap();
        r.game_rule(in_game());
        r.game(true);
        r.c.run_automation(secs(0));
        r.call(Call::AutomationResume(Empty {}));
        r.game(false);
        r.c.run_automation(secs(1));
        assert_eq!(r.c.desired, before_game());
        assert_eq!(r.saved(), None);
    }

    #[test]
    fn a_later_setting_shows_the_mode_after_the_retries_gave_up() {
        let mut r = started_without_ppd();
        for n in 1..100 {
            r.c.retry_restore(secs(n * 100));
        }
        r.ppd_up();
        r.call(Call::Power(r9t_protocol::rpc::PowerParams { profile: PowerProfile::Balanced }));
        assert_eq!(r.c.active_profile.as_deref(), Some("daily_cool"));
    }

    #[test]
    fn a_silent_ppd_keeps_start_up_tick_and_shutdown_short() {
        let Some(bus) = power::tests::MuteBus::start() else { return };
        let mut r = Rig::new();
        std::fs::write(r.state(LAST), serde_json::to_vec(&presets::thermal_preset("daily_cool").unwrap()).unwrap()).unwrap();
        r.restart();
        r.c.ppd = bus.ppd();
        r.c.baseline.profile = Some("balanced".into());
        let within = |what: &str, t: Instant| assert!(t.elapsed() < Duration::from_secs(3), "{what}: {:?}", t.elapsed());
        let t = Instant::now();
        r.c.restore_desired();
        within("start-up restore", t);
        r.c.restore_retry = Some(restore::Backoff::due(Instant::now()));
        std::thread::sleep(Duration::from_millis(1600));
        let t = Instant::now();
        r.c.tick();
        within("tick", t);
        let t = Instant::now();
        r.c.shutdown();
        within("shutdown", t);
        assert_eq!(r.boost(), ["1", "1"], "baseline restored past the silent ppd");
    }

    /// 8: RgbFrame/SessionEvent denetim kaydına girmez, diğer çağrılar girer.
    #[test]
    fn high_rate_calls_are_not_audited() {
        assert!(!audited("rgb_frame") && !audited("session_event"));
        assert!(audited("rgb_effect") && audited("session_register") && audited("auto"));
        let r = Rig::new();
        let audit = r.audit.clone();
        // Gerçek döngüyü sür: Control'ü iş parçacığına taşı.
        let Rig { c, dir, .. } = r;
        let (tx, rx) = mpsc::channel();
        let handle = ControlHandle { tx };
        let th = std::thread::spawn(move || c.run(rx, |_| {}));
        let _ = handle.call(Call::RgbFrame(RgbFrameParams { colors: vec![] }), peer(), 1);
        let _ = handle.call(Call::SessionEvent(SessionEventParams { event: SessionEvent::GameStopped }), peer(), 1);
        let _ = handle.call(Call::AutomationPause(Empty {}), peer(), 1);
        handle.shutdown();
        th.join().unwrap();
        let methods: Vec<String> = audit.lock().unwrap().latest(100).into_iter().map(|e| e.method).collect();
        assert!(methods.contains(&"automation_pause".to_string()), "{methods:?}");
        assert!(!methods.iter().any(|m| m == "rgb_frame" || m == "session_event"), "{methods:?}");
        drop(dir);
    }

    /// 6: oturum sahipliği son yol parçasıyla ve sd-bus kaçışıyla eşleşir.
    #[test]
    fn logind_session_match_is_exact_segment() {
        let own = "/org/freedesktop/login1/session/_32";
        assert!(session_matches(own, "2"));
        assert!(!session_matches(own, "12"), "ends_with burada yanlış eşlerdi");
        assert!(!session_matches("/org/freedesktop/login1/session/_312", "2"));
        assert!(session_matches("/org/freedesktop/login1/session/c1", "c1"));
        assert!(!session_matches("/org/freedesktop/login1/session/xc1", "c1"));
        assert!(session_matches("/org/freedesktop/login1/session/_310", "10"));
        assert!(session_matches(own, ""), "boş kimlik karşılaştırılmaz (user birimi)");
    }
}

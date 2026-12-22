//! CPU/GPU/power-profile writes with read-back and all-or-nothing profile rollback
//! (port of legacy `apply_profile`, docs/05 §2.7).

use std::cell::Cell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use r9t_hal::cpufreq::Cpufreq;
use r9t_hal::gpu::{Gpu, GpuProcess, GpuSample};
use r9t_hal::{HalError, Result};
use r9t_protocol::profile::{Epp, PowerProfile, ProfileSettings};

/// power-profiles-daemon over the system bus (`ActiveProfile` is writable).
pub struct Ppd {
    conn: Option<zbus::blocking::Connection>,
    silent_since: Cell<Option<Instant>>,
    /// Stand-in daemon for tests: `None` inside = not started yet.
    #[cfg(test)]
    fake: Option<FakePpd>,
}

#[cfg(test)]
pub(crate) type FakePpd = std::sync::Arc<std::sync::Mutex<Option<String>>>;

/// How long a call to power-profiles-daemon may take (well below `WatchdogSec=10`).
pub const PPD_TIMEOUT: Duration = Duration::from_secs(1);
const PPD_QUIET: Duration = Duration::from_millis(1500);

const PPD: [(&str, &str); 2] = [
    ("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles"),
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
];

impl Ppd {
    pub fn new() -> Self {
        // Kontrol iş parçacığı sınırsız beklemesin: yöntem çağrıları zaman aşımlı.
        Self {
            conn: connect(),
            silent_since: Cell::new(None),
            #[cfg(test)]
            fake: None,
        }
    }

    /// D-Bus'sız örnek (testler gerçek PPD'ye dokunmasın).
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        Self { conn: None, silent_since: Cell::new(None), fake: None }
    }

    #[cfg(test)]
    pub(crate) fn fake(state: FakePpd) -> Self {
        Self { fake: Some(state), ..Self::none() }
    }

    pub fn get(&self) -> Result<String> {
        #[cfg(test)]
        if let Some(f) = &self.fake {
            return f.lock().unwrap().clone().ok_or_else(|| HalError::Unsupported("power-profiles-daemon yok".into()));
        }
        self.find().map(|(_, profile)| profile)
    }

    pub fn set(&self, profile: PowerProfile) -> Result<()> {
        #[cfg(test)]
        if let Some(f) = &self.fake {
            self.get()?;
            *f.lock().unwrap() = Some(profile.as_str().into());
            return Ok(());
        }
        let (p, _) = self.find()?;
        let t = Instant::now();
        p.set_property("ActiveProfile", profile.as_str()).map_err(|e| {
            self.note_timeout(t);
            HalError::Verify(format!("PPD: {e}"))
        })?;
        if self.get()? != profile.as_str() {
            return Err(HalError::Verify("güç profili geri okunamadı".into()));
        }
        Ok(())
    }

    /// The daemon answering under either name and its profile. After a call timed out
    /// nothing is asked for `PPD_QUIET`, so one pass waits for a silent ppd only once.
    fn find(&self) -> Result<(zbus::blocking::Proxy<'_>, String)> {
        let silent = || HalError::Verify("PPD: power-profiles-daemon yanıt vermiyor".into());
        if self.silent_since.get().is_some_and(|t| t.elapsed() < PPD_QUIET) {
            return Err(silent());
        }
        let conn = self.conn.as_ref().ok_or_else(|| HalError::Unsupported("system D-Bus yok".into()))?;
        let t = Instant::now();
        match ask(conn) {
            Asked::Answer(p, profile) => Ok((p, profile)),
            Asked::Silent => {
                self.note_timeout(t);
                Err(silent())
            }
            Asked::Absent => Err(HalError::Unsupported("power-profiles-daemon yok".into())),
        }
    }

    fn note_timeout(&self, since: Instant) {
        if since.elapsed() >= PPD_TIMEOUT {
            self.silent_since.set(Some(Instant::now()));
        }
    }
}

enum Asked<'a> {
    Answer(zbus::blocking::Proxy<'a>, String),
    /// A call ran into the method timeout.
    Silent,
    Absent,
}

/// Reads `ActiveProfile` over the wire. The property cache must stay off: its first
/// fill waits for the daemon without any method timeout.
fn ask(conn: &zbus::blocking::Connection) -> Asked<'_> {
    for (dest, path) in PPD {
        let proxy = zbus::blocking::proxy::Builder::<zbus::blocking::Proxy<'_>>::new(conn)
            .destination(dest)
            .and_then(|b| b.path(path))
            .and_then(|b| b.interface(dest))
            .and_then(|b| b.cache_properties(zbus::proxy::CacheProperties::No).build());
        let Ok(proxy) = proxy else { continue };
        let t = Instant::now();
        match proxy.get_property::<String>("ActiveProfile") {
            Ok(v) => return Asked::Answer(proxy, v),
            // The other name is the same daemon: do not wait for it twice.
            Err(_) if t.elapsed() >= PPD_TIMEOUT => return Asked::Silent,
            Err(_) => {}
        }
    }
    Asked::Absent
}

/// The active power profile, if the daemon on `conn` (built with `PPD_TIMEOUT`) answers.
pub fn read_profile(conn: &zbus::blocking::Connection) -> Option<String> {
    match ask(conn) {
        Asked::Answer(_, profile) => Some(profile),
        _ => None,
    }
}

/// A system bus connection whose calls give up after `PPD_TIMEOUT`.
pub fn connect() -> Option<zbus::blocking::Connection> {
    zbus::blocking::connection::Builder::system().ok().and_then(|b| b.method_timeout(PPD_TIMEOUT).build().ok())
}

impl Default for Ppd {
    fn default() -> Self {
        Self::new()
    }
}

/// The daemon's GPU behind one type, so tests can put a fake one in `Control`.
pub struct AnyGpu(pub Box<dyn Gpu + Send>);

impl Gpu for AnyGpu {
    fn runtime_status(&self) -> Result<String> {
        self.0.runtime_status()
    }
    fn sample(&self) -> Result<GpuSample> {
        self.0.sample()
    }
    fn sample_fast(&self) -> Result<GpuSample> {
        self.0.sample_fast()
    }
    fn processes(&self) -> Result<Vec<GpuProcess>> {
        self.0.processes()
    }
    fn set_locked_clocks(&self, max_mhz: u32) -> Result<()> {
        self.0.set_locked_clocks(max_mhz)
    }
    fn reset_locked_clocks(&self) -> Result<()> {
        self.0.reset_locked_clocks()
    }
    fn nvml_calls(&self) -> u64 {
        self.0.nvml_calls()
    }
}

/// GPU locked-clock ceiling with an ownership marker so a crash is undone at start.
pub struct GpuClocks<G: Gpu> {
    pub gpu: G,
    marker: PathBuf,
    pub requested: Option<u32>,
}

impl<G: Gpu> GpuClocks<G> {
    pub fn new(gpu: G, state_dir: &std::path::Path) -> Self {
        Self { gpu, marker: state_dir.join("gpu-clock-owned"), requested: None }
    }

    /// Resets clocks left locked by a previous run (marker present).
    pub fn recover(&mut self) -> Result<bool> {
        if self.marker.exists() {
            self.gpu.reset_locked_clocks()?;
            let _ = std::fs::remove_file(&self.marker);
            return Ok(true);
        }
        Ok(false)
    }

    /// Ceiling in force as far as r9td knows: `0` none, `None` unknown (a lock left by
    /// an earlier run that could not be reset).
    pub fn applied(&self) -> Option<u32> {
        self.requested.or_else(|| (!self.marker.exists()).then_some(0))
    }

    /// `0` resets to automatic.
    pub fn set(&mut self, mhz: u32) -> Result<()> {
        if mhz == 0 {
            self.gpu.reset_locked_clocks()?;
            let _ = std::fs::remove_file(&self.marker);
            self.requested = None;
            return Ok(());
        }
        std::fs::write(&self.marker, mhz.to_string()).map_err(|e| HalError::io(&self.marker, e))?;
        match self.gpu.set_locked_clocks(mhz) {
            Ok(()) => {
                self.requested = Some(mhz);
                Ok(())
            }
            Err(e) => {
                if self.requested.is_none() {
                    let _ = std::fs::remove_file(&self.marker);
                }
                Err(e)
            }
        }
    }
}

/// Everything a profile may change, captured before applying it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PowerState {
    pub profile: Option<String>,
    pub boost: Option<bool>,
    pub cpu_max: Vec<(String, String)>,
    pub epp: Option<String>,
    pub gpu_mhz: Option<u32>,
}

/// `ppd` is `None` when the power profile will not be touched: it is not asked then.
pub fn capture<G: Gpu>(cpu: &Cpufreq, ppd: Option<&Ppd>, gpu: &GpuClocks<G>) -> PowerState {
    PowerState {
        profile: ppd.and_then(|p| p.get().ok()),
        boost: cpu.boost().ok().flatten(),
        cpu_max: cpu.snapshot_max().unwrap_or_default(),
        epp: cpu.epp().ok().flatten(),
        gpu_mhz: gpu.requested,
    }
}

/// Restores a captured state; every step is attempted, failures are joined. The power
/// profile goes first (ppd rewrites boost and EPP with it); a silent ppd only delays
/// the rest by its timeout.
pub fn restore<G: Gpu>(cpu: &Cpufreq, ppd: &Ppd, gpu: &mut GpuClocks<G>, s: &PowerState) -> Result<()> {
    let mut errors = Vec::new();
    if let Some(p) = s.profile.as_deref().and_then(|p| serde_json::from_value::<PowerProfile>(p.into()).ok()) {
        match ppd.set(p) {
            // Only shutdown paths call this; since r9td is no longer ordered after ppd
            // (systemd cycle), ppd may already be gone. The profile is restored at start.
            Ok(()) | Err(HalError::Unsupported(_)) => {}
            Err(e) => errors.push(e.to_string()),
        }
    }
    if let Some(b) = s.boost {
        if let Err(e) = cpu.set_boost(b) {
            errors.push(e.to_string());
        }
    }
    if !s.cpu_max.is_empty() {
        if let Err(e) = cpu.restore_max(&s.cpu_max) {
            errors.push(e.to_string());
        }
    }
    if let Some(e) = s.epp.as_deref().and_then(Epp::parse) {
        if let Err(err) = cpu.set_epp(e) {
            errors.push(err.to_string());
        }
    }
    if gpu.requested != s.gpu_mhz {
        if let Err(e) = gpu.set(s.gpu_mhz.unwrap_or(0)) {
            errors.push(e.to_string());
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(HalError::Verify(errors.join("; "))) }
}

/// Applies the power part of a profile (fan and RGB are handled by their owners).
/// Order: power profile → boost → CPU ceiling → EPP → GPU ceiling. On any failure the
/// captured state is restored and the error says whether restoration was complete.
pub fn apply<G: Gpu>(cpu: &Cpufreq, ppd: &Ppd, gpu: &mut GpuClocks<G>, s: &ProfileSettings) -> Result<()> {
    let before = capture(cpu, s.power_profile.map(|_| ppd), gpu);
    let result: Result<()> = (|| {
        if let Some(p) = s.power_profile {
            ppd.set(p)?;
        }
        if let Some(b) = s.boost_enabled {
            cpu.set_boost(b)?;
        }
        if let Some(mhz) = s.cpu_max_mhz {
            cpu.set_max_mhz(mhz)?;
        }
        if let Some(e) = s.cpu_epp {
            cpu.set_epp(e)?;
        }
        if let Some(mhz) = s.gpu_max_mhz {
            gpu.set(mhz)?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        return Err(match restore(cpu, ppd, gpu, &before) {
            Ok(()) => HalError::Verify(format!("{e}; önceki ayarlar geri yüklendi")),
            Err(r) => HalError::Verify(format!("{e}; geri yükleme eksik: {r}")),
        });
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A private bus whose power-profiles-daemon owns its names and never answers.
    pub(crate) struct MuteBus {
        daemon: std::process::Child,
        _mute: zbus::blocking::Connection,
        address: String,
    }

    impl MuteBus {
        /// `None` when dbus-daemon is not installed.
        pub(crate) fn start() -> Option<Self> {
            let mut daemon = std::process::Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(std::process::Stdio::piped())
                .spawn()
                .ok()?;
            let mut address = String::new();
            std::io::BufRead::read_line(&mut std::io::BufReader::new(daemon.stdout.take().unwrap()), &mut address).unwrap();
            let address = address.trim().to_owned();
            let mute = zbus::blocking::connection::Builder::address(address.as_str()).unwrap().build().unwrap();
            for (name, _) in PPD {
                mute.request_name(name).unwrap();
            }
            Some(Self { daemon, _mute: mute, address })
        }

        pub(crate) fn ppd(&self) -> Ppd {
            let conn = zbus::blocking::connection::Builder::address(self.address.as_str()).unwrap().method_timeout(PPD_TIMEOUT).build().unwrap();
            Ppd { conn: Some(conn), ..Ppd::none() }
        }
    }

    impl Drop for MuteBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    #[test]
    fn silent_ppd_is_asked_once_and_never_blocks_a_restore() {
        let Some(bus) = MuteBus::start() else { return };
        let ppd = bus.ppd();
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sys/devices/system/cpu/cpufreq/policy0");
        std::fs::create_dir_all(&p).unwrap();
        for (f, v) in [
            ("scaling_driver", "amd-pstate-epp"),
            ("amd_pstate_max_freq", "5386028"),
            ("cpuinfo_max_freq", "5386028"),
            ("scaling_min_freq", "421798"),
            ("scaling_max_freq", "2000000"),
            ("boost", "0"),
            ("energy_performance_preference", "power"),
            ("energy_performance_available_preferences", "performance balance_performance power"),
        ] {
            std::fs::write(p.join(f), v).unwrap();
        }
        let cpu = Cpufreq::new(r9t_hal::Sysfs::new(dir.path()));
        let mut gpu = GpuClocks::new(r9t_hal::gpu::fake::FakeGpu::default(), dir.path());
        let s = PowerState {
            profile: Some("balanced".into()),
            boost: Some(true),
            cpu_max: vec![("policy0".into(), "4000000".into())],
            epp: Some("performance".into()),
            gpu_mhz: None,
        };
        let t = Instant::now();
        assert!(restore(&cpu, &ppd, &mut gpu, &s).is_err());
        assert!(ppd.get().is_err() && ppd.set(PowerProfile::Balanced).is_err());
        assert!(t.elapsed() < Duration::from_millis(1900), "one timeout: {:?}", t.elapsed());
        let read = |f: &str| std::fs::read_to_string(p.join(f)).unwrap();
        assert_eq!((read("boost"), read("scaling_max_freq"), read("energy_performance_preference")), ("1".into(), "4000000".into(), "performance".into()));
        // The sampler's read is bounded too.
        let t = Instant::now();
        assert_eq!(read_profile(ppd.conn.as_ref().unwrap()), None);
        assert!(t.elapsed() < Duration::from_millis(1900), "{:?}", t.elapsed());
    }

    #[test]
    fn shutdown_restore_skips_a_stopped_ppd() {
        let dir = tempfile::tempdir().unwrap();
        let cpu = Cpufreq::new(r9t_hal::Sysfs::new(dir.path()));
        let mut gpu = GpuClocks::new(r9t_hal::gpu::fake::FakeGpu::default(), dir.path());
        let s = PowerState { profile: Some("balanced".into()), boost: None, cpu_max: vec![], epp: None, gpu_mhz: None };
        assert!(restore(&cpu, &Ppd::none(), &mut gpu, &s).is_ok(), "ppd yok: kapanış hatası sayılmaz");
    }
}

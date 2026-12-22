// Ortak durum: r9td anlık görüntüsü, geçmiş halka tamponu, yetenekler, politika ve
// r9t-session durumu. Tüm çağrılar Rust tarafındaki komutlardan geçer.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

// Sınıf alanları: `snap` ham tutulur (saniyede bir ~30 KB nesneyi derin vekile
// çevirmemek için); yeniden atama yine de tüm okuyucuları günceller.
class AppState {
  snap = $state.raw(null);
  caps = $state.raw(null);
  policy = $state.raw(null);
  session = $state.raw(null);
  hello = $state.raw(null);
  connected = $state(false);
  daemonError = $state(null);
  sessionError = $state(null);
  toasts = $state([]);
  tick = $state(0);
  view = $state('home');
  tab = $state('general'); // Sistem sekmesi: general modes automation care
  pending = $state({});
  coolingDraft = $state.raw(null); // Soğutma'da uygulanmamış taslak
}

export const app = new AppState();

const PAGES = ['home', 'cooling', 'keyboard', 'display', 'system'];
const OLD_VIEWS = { overview: 'home', performance: 'cooling', hardware: 'system', profiles: 'system' };

/** Sayfaya git; eski görünüm adları eşlenir, bilinmeyen ad yok sayılır. */
export function goto(view) {
  const next = OLD_VIEWS[view] ?? view;
  if (!PAGES.includes(next)) return;
  if (view === 'profiles') app.tab = 'modes';
  app.view = next;
}

/** 1 Hz halka tamponu (en çok 300 nokta). Dizi reaktif değil; `app.tick` değişimi bildirir. */
export const history = { points: [] };
const HISTORY_MAX = 300;

export const val = (f) => (f && f.value !== undefined ? f.value : null);
export const ageMs = (f) => (f ? f.age_ms : null);
export const isFresh = (f, maxMs = 10000) => !!f && f.value != null && f.age_ms != null && f.age_ms <= maxMs;

export function fmt(x, digits = 0, unit = '') {
  if (x == null || typeof x !== 'number' || !Number.isFinite(x)) return '—';
  const s = x.toLocaleString('tr-TR', { minimumFractionDigits: digits, maximumFractionDigits: digits });
  return unit ? `${s} ${unit}` : s;
}

export const POWER_NAMES = { 'power-saver': 'Güç tasarrufu', balanced: 'Dengeli', performance: 'Performans' };
export const EPP_NAMES = {
  performance: 'Performans',
  balance_performance: 'Dengeli performans',
  balance_power: 'Dengeli tasarruf',
  power: 'Tasarruf',
};
export const SCENARIO_NAMES = { quiet: 'Sessiz', balanced: 'Dengeli', game: 'Oyun', turbo: 'Turbo' };

const ERROR_TEXT = {
  '-32006': 'r9td salt okunur (gölge) modda; değişiklik yapılamaz. Denetim için r9td etkin olmalı.',
  '-32001': 'Yetki verilmedi (r9t grubu ya da polkit onayı gerekli).',
  '-32002': 'Bu donanımda desteklenmiyor.',
  '-32003': 'Donanım meşgul ya da uyku sürüyor; biraz sonra yeniden deneyin.',
};

const SPECIFIC = new Set(['-32001', '-32002', '-32003']);

export function errorText(e) {
  if (!e) return 'Bilinmeyen hata';
  if (typeof e === 'string') return e;
  if (e.kind === 'connect') return `Servise bağlanılamadı: ${e.message}`;
  const base = ERROR_TEXT[String(e.code)];
  // Sunucunun kendi Türkçe cümlesi genel kalıptan doğrudur (ör. "süreç yok" yetki
  // koduyla, "Turbo yalnız prizde kullanılır" meşgul koduyla gelir).
  if (SPECIFIC.has(String(e.code)) && /[çğıöşüÇĞİÖŞÜ]/.test(e.message ?? '') && e.message.includes(' ')) {
    return e.message[0].toLocaleUpperCase('tr-TR') + e.message.slice(1);
  }
  return base && e.message ? `${base} (${e.message})` : base || e.message || JSON.stringify(e);
}

let toastSeq = 1;
export function toast(text, kind = 'ok', ms = 4500) {
  const id = toastSeq++;
  app.toasts.push({ id, text, kind });
  setTimeout(() => {
    const i = app.toasts.findIndex((t) => t.id === id);
    if (i >= 0) app.toasts.splice(i, 1);
  }, ms);
}

/** Salt okunur r9td çağrısı (hata fırlatır, bildirim göstermez). */
export function read(method, params = {}) {
  return invoke('daemon_call', { method, params });
}

/**
 * Denetim çağrısı: bekleme durumu, sonuç bildirimi. `key` aynı düğmenin tekrar
 * basılmasını engeller. Başarıda r9td'nin `message` alanı gösterilir.
 */
export async function control(method, params = {}, { key = method, quiet = false } = {}) {
  if (app.pending[key]) return null;
  app.pending[key] = true;
  try {
    const r = await invoke('daemon_call', { method, params });
    if (!quiet) toast(r?.message || 'Uygulandı.', r?.verified === false ? 'warn' : 'ok');
    // r9td last.json'u bu yöntemlerde de günceller; profil kaydı bayat değer okumasın.
    if (['configure', 'automation_pause', 'automation_resume', 'profile', 'apply_profile', 'curve', 'rgb', 'rgb_map', 'rgb_brightness', 'auto', 'fan_boost', 'fan_preset', 'manual', 'scenario', 'thermal_preset', 'power', 'boost', 'temperature_target', 'temperature_target_stop'].includes(method)) {
      refreshPolicy();
    }
    return r ?? {};
  } catch (e) {
    toast(errorText(e), 'bad', 7000);
    return null;
  } finally {
    delete app.pending[key];
  }
}

export async function session(method, params = {}, { notify = true } = {}) {
  try {
    const r = await invoke('session_call', { method, params });
    app.sessionError = null;
    return r;
  } catch (e) {
    if (notify) toast(e?.kind === 'connect' ? 'r9t-session çalışmıyor (systemctl --user start r9t-session).' : errorText(e), 'bad', 7000);
    if (e?.kind === 'connect') app.sessionError = 'r9t-session çalışmıyor';
    throw e;
  }
}

export async function refreshSession() {
  try {
    app.session = await invoke('session_call', { method: 'status', params: {} });
    app.sessionError = null;
  } catch (e) {
    app.session = null;
    app.sessionError = e?.kind === 'connect' ? 'r9t-session çalışmıyor' : errorText(e);
  }
}

export async function refreshPolicy() {
  try {
    app.policy = await read('policy');
  } catch {
    app.policy = null;
  }
}

/** Yetenek: `available` + gerekçe. Bilinmeyen yetenek etkin sayılmaz. */
export function cap(id) {
  const c = app.caps?.probe?.capabilities?.find((x) => x.id === id);
  return c ? { ok: !!c.available, reason: c.reason || '' } : { ok: false, reason: 'yetenek bilgisi yok' };
}

export const isShadow = () => app.snap?.authority?.state === 'shadow' || app.caps?.mode === 'shadow';
export const canControl = () => app.connected && !isShadow();

function pointFromSnap(s) {
  return {
    t: s.taken_at_ms,
    cpu_c: val(s.cpu.ec_temp_c),
    gpu_c: val(s.gpu.ec_temp_c),
    cpu_w: val(s.cpu.package_w),
    gpu_w: val(s.gpu.power_w),
    cpu_rpm: val(s.fans.cpu_rpm),
    gpu_rpm: val(s.fans.gpu_rpm),
    battery_w: val(s.power.battery.power_w),
  };
}

/** r9td'nin 1 Hz geçmişiyle doldurur: gizliyken ve odak dışındayken (5 sn'de bir
 *  örnek) oluşan boşluklar kapanır; r9td'den yeni yerel noktalar korunur. */
async function prefillHistory() {
  try {
    const h = await read('history', { seconds: 300 });
    const pts = (h.points || []).map((p) => ({ ...p, t: p.t_ms }));
    if (!pts.length) return;
    const newest = pts[pts.length - 1].t;
    history.points = [...pts, ...history.points.filter((p) => p.t > newest)].slice(-HISTORY_MAX);
    app.tick++;
  } catch {
    /* geçmiş yoksa canlı akış doldurur */
  }
}

let capsRetry;
/** Yetenek okuması başarısızsa bağlantı sürdükçe yeniden dener. */
async function loadCaps() {
  clearTimeout(capsRetry);
  try {
    app.caps = await read('capabilities');
  } catch {
    app.caps = null;
    capsRetry = setTimeout(() => app.connected && loadCaps(), 3000);
  }
}

async function onConnected() {
  await loadCaps();
  refreshPolicy();
  prefillHistory();
}

export async function start() {
  try {
    const info = await invoke('app_info');
    if (info.view) goto(info.view);
  } catch {
    /* tarayıcıda geliştirme */
  }
  await listen('navigate', (e) => goto(e.payload));
  // Odak dışında Rust örnekleri 5 sn'de bir yollar (olayın kendisi de WebKit'e
  // pahalı, docs/14); odak gelince geçmiş r9td'den doldurulur. Odaktayken ekran
  // etkileşimde 1 Hz, 15 sn girdi yoksa 3 sn'de bir tazelenir (boşta CPU < %1).
  // Termal alarm her zaman anında gösterilir (Rust da alarmda her örneği yollar).
  let lastPaint = 0;
  let lastInput = Date.now();
  let activeProfile;
  for (const ev of ['pointermove', 'pointerdown', 'keydown', 'wheel']) {
    window.addEventListener(ev, () => (lastInput = Date.now()), { passive: true, capture: true });
  }
  await listen('snapshot', (e) => {
    const s = e.payload;
    // Mod tepsiden, otomasyondan ya da CLI'den değişmiş olabilir.
    const active = s.authority?.active_profile ?? null;
    if (activeProfile !== undefined && active !== activeProfile) refreshPolicy();
    activeProfile = active;
    const p = pointFromSnap(s);
    const last = history.points[history.points.length - 1];
    if (!last || p.t > last.t) {
      history.points.push(p);
      if (history.points.length > HISTORY_MAX) history.points.splice(0, history.points.length - HISTORY_MAX);
    }
    const now = Date.now();
    const alarm = s.authority?.guard_active || s.fans?.thermal_override?.value;
    const watching = document.hasFocus() && now - lastInput < 15000;
    if (watching || alarm || now - lastPaint >= 2900 || !app.snap) {
      lastPaint = now;
      app.snap = s;
      app.tick++;
    }
  });
  window.addEventListener('focus', () => {
    lastInput = Date.now();
    if (app.connected) prefillHistory();
    app.tick++;
  });
  await listen('daemon', (e) => {
    const was = app.connected;
    app.connected = !!e.payload.connected;
    app.daemonError = e.payload.error ? errorText(e.payload.error) : null;
    // Kopunca donmuş değerler canlı sanılmasın.
    if (!app.connected && was) app.snap = null;
    if (app.connected) {
      app.hello = e.payload.hello;
      if (!was) onConnected();
    }
  });
  await listen('tray-result', (e) => {
    const r = e.payload;
    toast(r.ok ? `Tepsi: ${r.name} uygulandı.` : errorText(r.error), r.ok ? 'ok' : 'bad');
    refreshPolicy();
  });
  await listen('shown', () => {
    // Gizliyken anlık görüntü gönderilmez: boşluğu geçmişten doldur.
    if (app.connected) prefillHistory();
    refreshSession();
  });
  // Abonelik zaten bağlıysa ilk "daemon" olayı kaçmış olabilir.
  try {
    app.hello = await read('hello', { protocol_version: 1, client: 'r9t-studio-ui' });
    app.connected = true;
    const st = await read('status');
    // Dinleyici daha yeni bir görüntü getirmiş olabilir; ezme.
    if (!app.snap || st.taken_at_ms >= app.snap.taken_at_ms) {
      app.snap = st;
      app.tick++;
    }
    onConnected();
  } catch (e) {
    app.daemonError = errorText(e);
  }
  refreshSession();
}

/** Bileşen görünürken periyodik iş; `document.hidden` iken çalışmaz. */
export function every(ms, fn) {
  fn();
  const id = setInterval(() => {
    if (!document.hidden) fn();
  }, ms);
  return () => clearInterval(id);
}

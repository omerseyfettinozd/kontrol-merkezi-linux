// Sistem sekmelerinin ortak yardımcıları.
import { app, fmt, control, refreshPolicy, toast, POWER_NAMES, EPP_NAMES } from '../state.svelte.js';
import { modes, activeKey } from '../modes.js';

export const CTL_REASON = 'r9td denetimde değil (gölge modu ya da bağlantı yok)';
export const SESSION_REASON = 'r9t-session çalışmıyor (systemctl --user start r9t-session)';
export const COPY_SUFFIX = ' (hazır)';

export const clone = (x) => JSON.parse(JSON.stringify(x));

// Anahtar sırasından ve boş alanlardan bağımsız karşılaştırma metni.
const sorted = (v) =>
  Array.isArray(v)
    ? v.map(sorted)
    : v && typeof v === 'object'
      ? Object.fromEntries(Object.keys(v).filter((k) => v[k] != null).sort().map((k) => [k, sorted(v[k])]))
      : v;
export const canon = (v) => JSON.stringify(sorted(v));

// Belge ek alan kabul etmiyor: otomasyon için kopyalanan hazır modların son yazılan
// hali burada tutulur; böylece eskimiş kopya, kullanıcının aynı adlı modundan ayrılır.
const COPIES = 'r9t-mode-copies';
function written() {
  try {
    return JSON.parse(localStorage.getItem(COPIES)) ?? {};
  } catch {
    return {};
  }
}
export function rememberCopies(doc) {
  const data = written();
  for (const m of modes(app.caps)) {
    for (const name of [m.name, m.name + COPY_SUFFIX]) {
      const p = doc.profiles[name];
      if (p && canon(p) === canon(m.settings)) data[name] = canon(p);
    }
  }
  try {
    localStorage.setItem(COPIES, JSON.stringify(data));
  } catch {
    /* depo yazılamıyor: eskimiş kopya kullanıcı modu sayılır */
  }
}

/** Kayıtlı mod bir hazır modun kopyasıysa o hazır mod, değilse null. */
export function copyOf(name, settings) {
  for (const m of modes(app.caps)) {
    if (name === m.name + COPY_SUFFIX) return m;
    if (name === m.name && (canon(settings) === canon(m.settings) || written()[name] === canon(settings))) return m;
  }
  return null;
}

/** Etkin profil adı ya da anahtarı için okunur ad. */
export function profileLabel(p) {
  if (!p) return '—';
  const key = activeKey({ authority: { active_profile: p } });
  return modes(app.caps).find((m) => m.key === key)?.name ?? p;
}

/** İşlemden hemen önceki en yeni belge; okunamazsa null. */
export async function latestDoc() {
  await refreshPolicy();
  const doc = app.policy?.document;
  if (!doc) {
    toast('Kayıtlı modlar okunamadı; hiçbir şey yazılmadı.', 'bad');
    return null;
  }
  return clone(doc);
}

export async function saveDoc(next, message) {
  const r = await control('configure', { document: next }, { key: 'configure', quiet: true });
  if (!r) return false;
  app.policy = { ...app.policy, document: next };
  toast(message);
  return true;
}

export function fanText(f) {
  if (!f) return '—';
  if (f.mode === 'manual') return `elle %${f.cpu}/%${f.gpu}`;
  if (f.mode === 'curve') return `özel eğri (${f.points.length} nokta)`;
  if (f.mode === 'preset') return { quiet: 'sessiz', balanced: 'dengeli', cool: 'serin', maximum: 'en yüksek' }[f.preset] ?? f.preset;
  return { auto: 'otomatik', boost: 'tam hız' }[f.mode] ?? f.mode;
}

const limit = (v) => (v == null ? '—' : v === 0 ? 'sınırsız' : `${fmt(v)} MHz`);

/** Kayıtlı modların yan yana dökümü. */
export const ROWS = [
  ['Güç profili', (p) => POWER_NAMES[p.power_profile] ?? '—'],
  ['İşlemci boost', (p) => (p.boost_enabled == null ? '—' : p.boost_enabled ? 'açık' : 'kapalı')],
  ['İşlemci tavanı', (p) => limit(p.cpu_max_mhz)],
  ['Ekran kartı tavanı', (p) => limit(p.gpu_max_mhz)],
  ['Güç tercihi', (p) => EPP_NAMES[p.cpu_epp] ?? '—'],
  ['Fan', (p) => fanText(p.fan)],
  ['Klavye', (p) => (p.rgb_map ? 'tuş tuş renk' : p.rgb ? 'tek renk' : '—')],
  ['Parlaklık', (p) => (p.brightness == null ? '—' : `%${p.brightness}`)],
];

export function summary(p) {
  const parts = [];
  if (p.cpu_max_mhz != null) parts.push(`işlemci ${limit(p.cpu_max_mhz)}`);
  if (p.gpu_max_mhz != null) parts.push(`ekran kartı ${limit(p.gpu_max_mhz)}`);
  if (p.fan) parts.push(`fan ${fanText(p.fan)}`);
  if (!parts.length && p.power_profile) parts.push(POWER_NAMES[p.power_profile] ?? p.power_profile);
  const text = parts.join(', ');
  return text ? text[0].toLocaleUpperCase('tr-TR') + text.slice(1) : 'Yalnız klavye ayarı';
}

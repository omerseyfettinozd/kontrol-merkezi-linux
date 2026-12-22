// Hazır modlar: liste ve sıra sunucudan gelir (capabilities.thermal_presets, docs/17).

const SCENARIO_MODE = { quiet: 'quiet', balanced: 'daily_cool', game: 'gaming_cool', turbo: 'turbo' };
const MODE_KEYS = ['library', 'quiet', 'balanced_cool', 'daily_cool', 'gaming_cool', 'smooth', 'sweet_spot', 'turbo'];

export function modes(caps) {
  return (caps?.thermal_presets ?? []).map(({ key, name, short, description, group, settings }) => ({
    key,
    name,
    short,
    description,
    group,
    settings,
  }));
}

/** Etkin modun anahtarı; etkin ayar hazır bir moda karşılık gelmiyorsa null. */
export function activeKey(snap) {
  const p = snap?.authority?.active_profile;
  if (!p) return null;
  if (p.startsWith('senaryo:')) return SCENARIO_MODE[p.slice(8)] ?? null;
  return MODE_KEYS.includes(p) ? p : null;
}

/** MHz sınırı: 0 = sınır yok, null = bilinmiyor. */
export function mhz(v) {
  if (v == null || !Number.isFinite(v)) return '—';
  return v === 0 ? 'Sınırsız' : `${v.toLocaleString('tr-TR')} MHz`;
}

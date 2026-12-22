// Klavye sayfasının durumu: sayfadan ayrılınca korunur (uygulanmamış boya, efekt,
// yarım eşleştirme). Donanıma giden her işlem `serial` sırasından geçer.
import { app, control, session, refreshSession, read, toast } from '../state.svelte.js';
import { CHANNELS, toHex, toRgb } from './layout.js';

const initial = () => ({
  frame: Array(CHANNELS).fill('#ffffff'),
  applied: null,
  edited: false,
  brightness: 40,
  color: '#a8202a',
  effect: null,
  period: 3000,
  speed: 5,
  view: 'keys',
  keymap: null,
  draft: null,
  busy: 0,
});

export const kb = $state(initial());
let chain = Promise.resolve();

export function resetKeyboard() {
  Object.assign(kb, initial());
  chain = Promise.resolve();
}

/** Sırayla çalıştırır: iki denetim çağrısı üst üste binmez. `fn` içinden çağrılmaz. */
export function serial(fn) {
  kb.busy++;
  const run = chain.then(fn).finally(() => kb.busy--);
  chain = run.catch(() => {});
  return run;
}

export const dirty = () => (kb.applied ? kb.frame.some((c, i) => c !== kb.applied[i]) : kb.edited);

/** Bilinen efekt: ses (oturumdan) ya da servisin bildirdiği / burada seçilen. */
export function effectNow() {
  if (app.session?.audio_reactive) return 'audio';
  if (kb.effect === 'audio' && app.session) return null;
  return kb.effect;
}

export function paintChannels(channels, color = kb.color) {
  for (const i of channels) kb.frame[i] = color;
  kb.edited = true;
}

export function revert() {
  if (kb.applied) kb.frame = [...kb.applied];
  kb.edited = false;
}

const KINDS = { static: 'static', breathing: 'breathing', wave: 'wave', thermal_gradient: 'thermal', audio_reactive: 'audio' };

/** Servisin bildirdiği efekt (`rgb_state.effect`, null = sabit renk). */
function adopt(effect) {
  kb.effect = effect ? (KINDS[effect.kind] ?? null) : 'static';
  if (effect?.kind === 'breathing') kb.period = effect.period_ms;
  if (effect?.kind === 'wave') kb.speed = effect.speed;
}

function lastColors() {
  const last = app.policy?.last;
  if (last?.rgb_map?.length === CHANNELS) return last.rgb_map.map(toHex);
  return last?.rgb ? Array(CHANNELS).fill(toHex(last.rgb)) : null;
}

/** Klavyenin geri okunan renkleri; okunamazsa son uygulanan harita. Boyayı ezmez. */
export async function seed() {
  let colors = null, brightness = null;
  try {
    const r = await read('rgb_state');
    if (r.effect !== undefined) adopt(r.effect);
    const effect = r.effect === undefined ? effectNow() : r.effect && KINDS[r.effect.kind];
    // Çalışan bir efektin ara karesi harita sanılmasın.
    if (effect && effect !== 'static') {
      // Eski servis efekti bildirmez: bilinen harita varsa hiçbir şeye dokunma.
      if (r.effect === undefined && kb.applied) return;
      if (r.effect !== undefined) colors = kb.applied ? null : lastColors();
      else if (r.colors?.length === CHANNELS) colors = r.colors.map(toHex);
    } else if (r.colors?.length === CHANNELS) {
      colors = r.colors.map(toHex);
    }
    if (r.brightness != null && r.max) brightness = Math.round((r.brightness / r.max) * 100);
  } catch {
    const effect = effectNow();
    if (kb.applied && effect && effect !== 'static') return;
    colors = lastColors();
    brightness = app.policy?.last?.brightness ?? null;
  }
  if (colors) {
    const keep = dirty();
    kb.applied = colors;
    if (!keep) {
      kb.frame = [...colors];
      kb.edited = false;
    }
  }
  if (brightness != null) kb.brightness = brightness;
}

async function sendMap() {
  const colors = [...kb.frame];
  const r = await control('rgb_map', { colors: colors.map(toRgb), brightness: kb.brightness }, { key: 'rgb' });
  if (!r) return false;
  kb.applied = colors;
  kb.edited = false;
  return true;
}

async function audioOff() {
  if (kb.effect !== 'audio' && !app.session?.audio_reactive) return;
  try {
    await session('audio_reactive', { enabled: false }, { notify: false });
  } catch {
    /* oturum yoksa zaten kapalı */
  }
  await refreshSession();
}

const effectParams = (kind) =>
  ({
    breathing: { kind: 'breathing', rgb: toRgb(kb.color), period_ms: kb.period, use_map: true },
    wave: { kind: 'wave', speed: kb.speed, use_map: true },
    thermal: { kind: 'thermal_gradient' },
    audio: { kind: 'audio_reactive' },
  })[kind];

export async function sendEffect(kind, opts = {}) {
  const r = await control('rgb_effect', { effect: effectParams(kind) }, { key: 'effect', ...opts });
  if (r) kb.effect = kind;
  return !!r;
}

/** Boyayı gönderir; nefes/dalga sürüyorsa yeni haritayla yeniden başlatır. */
export const applyFrame = () =>
  serial(async () => {
    const effect = effectNow();
    if (!(await sendMap())) return;
    if (effect === 'breathing' || effect === 'wave') await sendEffect(effect);
    else kb.effect = 'static';
  });

export const chooseEffect = (kind) =>
  serial(async () => {
    if (kind === 'audio') {
      if (!(await sendEffect('audio', { quiet: true }))) return;
      try {
        await session('audio_reactive', { enabled: true });
        toast('Ses tepkili aydınlatma açıldı (varsayılan çıkışın monitörü).');
      } catch {
        kb.effect = 'static';
      }
      await refreshSession();
      return;
    }
    await audioOff();
    if (kind === 'static') {
      if (await sendMap()) kb.effect = 'static';
      return;
    }
    // use_map son uygulanan haritayı oynatır: bekleyen boya önce gider.
    if (kind !== 'thermal' && dirty() && !(await sendMap())) return;
    await sendEffect(kind);
  });

export const resendEffect = (kind) =>
  serial(async () => {
    if (effectNow() === kind) await sendEffect(kind);
  });

export const sendBrightness = () => serial(() => control('rgb_brightness', { brightness: kb.brightness }, { key: 'bright' }));

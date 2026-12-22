// Sistem sayfası: dört durumda render, hazır mod otomasyonu, birleştirerek kayıt,
// silme onayı, kaydedilmemiş değişiklikler ve dışa/içe aktarma.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, cleanup, fireEvent } from '@testing-library/svelte';
import { tick } from 'svelte';
import { snap, unavailableCaps, goodCaps } from './fixtures.js';

const calls = [];
let doc;
let exported;
let session;
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd, args = {}) => {
    calls.push([cmd, args]);
    if (cmd === 'daemon_call') {
      if (args.method === 'policy') return { document: structuredClone(doc), paused: false, last: {} };
      if (args.method === 'events') return { events: [] };
      if (args.method === 'configure') doc = structuredClone(args.params.document);
      return { message: 'tamam' };
    }
    if (cmd === 'session_call') {
      if (!session) throw { code: -1, kind: 'connect', message: 'oturum yok' };
      return args.method === 'status' ? session : {};
    }
    if (cmd === 'processes') return { total: 2, processes: [{ pid: 7, start_time: 70, name: 'firefox', cpu_pct: 3, rss: 1e9 }, { pid: 8, start_time: 80, name: 'Hyprland', cpu_pct: 1, rss: 1e8 }] };
    if (cmd === 'sleep_snapshot') return { time: 1, stats: {}, battery: null };
    if (cmd === 'sleep_baseline') return null;
    if (cmd === 'export_file') {
      exported = args.content;
      return '/tmp/x.json';
    }
    throw new Error(`test: bilinmeyen komut ${cmd}`);
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

const { app } = await import('../lib/state.svelte.js');
const { discard } = await import('../lib/system/draft.svelte.js');
const System = (await import('../lib/pages/System.svelte')).default;

const settings = (mhz) => ({ boost_enabled: false, cpu_max_mhz: mhz, fan: { mode: 'auto' } });
const preset = (key, name, mhz) => ({ key, name, short: 'kısa', description: 'açıklama', group: 'daily', settings: settings(mhz) });
const caps = (base) => ({ ...base, thermal_presets: [preset('quiet', 'Sessiz', 1800), preset('daily_cool', 'Günlük', 2400), preset('turbo', 'Turbo', 0)] });
const newDoc = () => ({
  schema: 3,
  profiles: { Benim: settings(3500) },
  automation: { startup: null, ac: null, battery: null, apps: [], low_hz_on_battery: false, lighting_timeout: 0 },
});

const STATES = {
  'bağlantı yok': () => Object.assign(app, { connected: false, snap: null, caps: null, policy: null, session: null }),
  'sensörler null': () => Object.assign(app, { connected: true, snap: snap({ empty: true }), caps: caps(goodCaps), policy: null }),
  'probe okunamadı': () => Object.assign(app, { connected: true, snap: snap(), caps: caps(unavailableCaps), policy: null }),
  'tam veri': () => Object.assign(app, { connected: true, snap: snap(), caps: caps(goodCaps), policy: { document: structuredClone(doc), paused: false, last: {} } }),
};

const settle = () => new Promise((r) => setTimeout(r, 20));
const configured = () => calls.filter(([c, a]) => c === 'daemon_call' && a.method === 'configure').map(([, a]) => a.params.document);
const button = (root, text) => [...root.querySelectorAll('button')].find((b) => b.textContent.trim() === text);
async function open(tab, state = 'tam veri') {
  app.tab = tab;
  STATES[state]();
  const r = render(System);
  await settle();
  return r;
}
async function pick(container, slot, value) {
  await fireEvent.change(container.querySelector(`[data-slot="${slot}"]`), { target: { value } });
  await tick();
}

beforeEach(() => {
  calls.length = 0;
  doc = newDoc();
  exported = null;
  session = null;
  app.pending = {};
  app.toasts = [];
  localStorage.clear();
  discard();
});
afterEach(() => cleanup());

describe.each(['general', 'modes', 'automation', 'care'])('Sistem %s', (tab) => {
  it.each(Object.keys(STATES))('%s durumunda render olur', async (state) => {
    const { container } = await open(tab, state);
    expect(container.textContent).toContain('Sistem');
    if (state === 'sensörler null' || state === 'bağlantı yok') expect(container.textContent).not.toMatch(/(^|[^\d.])0(\.0)?\s*°C/);
  });
});

describe('Otomasyon', () => {
  it('hazır mod seçilince modu belgeye koyar; başka yerde değişen alanlar korunur', async () => {
    const { container } = await open('automation');
    await pick(container, 'ac', 'm:daily_cool');
    // Belge bu arada başka yerden değişmiş olsun; kayıt en yenisinin üstüne yapılır.
    doc.automation.low_hz_on_battery = true;
    doc.automation.lighting_timeout = 90;
    await fireEvent.click(button(container, 'Kaydet'));
    await settle();
    const [sent] = configured();
    expect(sent.profiles['Günlük']).toEqual(settings(2400));
    expect(sent.automation).toMatchObject({ ac: 'Günlük', low_hz_on_battery: true, lighting_timeout: 90 });
    expect(button(container, 'Kaydet')).toBeUndefined();
    expect(container.querySelector('[data-slot="ac"]').value).toBe('m:daily_cool');
  });

  it('aynı adlı farklı kayıtlı mod ezilmez', async () => {
    doc.profiles['Günlük'] = settings(3000);
    const { container } = await open('automation');
    await pick(container, 'ac', 'm:daily_cool');
    await fireEvent.click(button(container, 'Kaydet'));
    await settle();
    const [sent] = configured();
    expect(sent.profiles['Günlük']).toEqual(settings(3000));
    expect(sent.profiles['Günlük (hazır)']).toEqual(settings(2400));
    expect(sent.automation.ac).toBe('Günlük (hazır)');
  });

  it('pil için Turbo sunulmaz', async () => {
    const { container } = await open('automation');
    const values = (slot) => [...container.querySelector(`[data-slot="${slot}"]`).options].map((o) => o.value);
    expect(values('ac')).toContain('m:turbo');
    expect(values('battery')).not.toContain('m:turbo');
  });

  it('kaydedilmemiş değişiklik politika yenilemesinden ve sekme değişiminden sağ çıkar', async () => {
    const { container } = await open('automation');
    await pick(container, 'startup', 'p:Benim');
    app.policy = { document: structuredClone(doc), paused: false, last: {} };
    await tick();
    app.tab = 'care';
    await tick();
    app.tab = 'automation';
    await settle();
    expect(container.querySelector('[data-slot="startup"]').value).toBe('p:Benim');
    await fireEvent.click(button(container, 'Değişiklikleri at'));
    expect(container.querySelector('[data-slot="startup"]').value).toBe('');
    expect(configured()).toHaveLength(0);
  });

  it('kural ekler', async () => {
    const { container } = await open('automation');
    await fireEvent.click(button(container, 'Kural ekle'));
    await fireEvent.input(container.querySelector('form input'), { target: { value: 'class:steam_app_*' } });
    await fireEvent.change(container.querySelector('form select'), { target: { value: 'm:quiet' } });
    await fireEvent.click(button(container, 'Ekle'));
    await fireEvent.click(button(container, 'Kaydet'));
    await settle();
    expect(configured()[0].automation.apps).toEqual([{ executable: 'class:steam_app_*', profile: 'Sessiz' }]);
  });
});

describe('Modlarım', () => {
  it('silme onay ister', async () => {
    const { container } = await open('modes');
    await fireEvent.click(button(container, 'Sil'));
    await settle();
    expect(configured()).toHaveLength(0);
    await fireEvent.click(button(container, 'Evet, sil'), { detail: 1 });
    await settle();
    expect(configured()[0].profiles).toEqual({});
  });

  it('dışa aktarılan dosya geri alınır, ad çakışması numaralanır', async () => {
    const { container } = await open('modes');
    await fireEvent.click(button(container, 'Dışa aktar'));
    await settle();
    const input = container.querySelector('input[type="file"]');
    Object.defineProperty(input, 'files', { value: [{ text: async () => exported }], configurable: true });
    await fireEvent.change(input);
    await settle();
    expect(configured()[0].profiles).toEqual({ Benim: settings(3500), 'Benim (2)': settings(3500) });
  });

  it('geçersiz dosya yazılmaz', async () => {
    const { container } = await open('modes');
    const input = container.querySelector('input[type="file"]');
    Object.defineProperty(input, 'files', { value: [{ text: async () => '{"x":1}' }], configurable: true });
    await fireEvent.change(input);
    await settle();
    expect(configured()).toHaveLength(0);
    expect(app.toasts.at(-1).kind).toBe('bad');
  });
});

describe('Bakım', () => {
  it('süreç kapatma onay ister; masaüstü bileşeni korunur', async () => {
    session = { volume: [50, false], mic: [100, false], wifi: true, bluetooth: true };
    const { container } = await open('care');
    app.session = session;
    await tick();
    expect(container.querySelector('[data-pid="8"]').textContent).toContain('Korunur');
    const row = container.querySelector('[data-pid="7"]');
    await fireEvent.click(button(row, 'Kapat'));
    const killed = () => calls.filter(([c, a]) => c === 'session_call' && a.method === 'kill_process');
    expect(killed()).toHaveLength(0);
    await fireEvent.click(button(row, 'Evet, kapat'), { detail: 1 });
    await settle();
    expect(killed()[0][1].params).toEqual({ pid: 7, start_time: 70 });
  });
});

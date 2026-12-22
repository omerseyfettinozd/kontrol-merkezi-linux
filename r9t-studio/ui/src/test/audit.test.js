// 2026-12-22 arayüz denetiminde bulunan hataların testleri.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, cleanup, fireEvent } from '@testing-library/svelte';
import { tick } from 'svelte';
import { snap, goodCaps } from './fixtures.js';

const calls = [];
let last = {};
let document_;
let failCaps = 0;
let gate = null; // bekletilen çağrılar
let effectReply;
const held = async () => gate && (await new Promise((r) => gate.push(r)));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd, args = {}) => {
    calls.push([cmd, args]);
    if (cmd === 'daemon_call') {
      if (args.method === 'policy') return { document: structuredClone(document_), paused: false, last };
      if (args.method === 'rgb_state') return { colors: Array.from({ length: 126 }, () => [1, 2, 3]), brightness: 20, max: 50, effect: effectReply };
      if (args.method === 'capabilities') {
        if (failCaps-- > 0) throw { code: -32003, message: 'meşgul' };
        return goodCaps;
      }
      if (args.method === 'hello') return { version: '1', protocol_version: 1 };
      if (args.method === 'status') return snap();
      if (args.method === 'history') return { points: [] };
      if (args.method === 'events') return { events: [] };
      if (args.method === 'profile') await held();
      return { message: 'tamam' };
    }
    if (cmd === 'session_call') {
      if (args.method === 'set_brightness' || args.method === 'set_volume') await held();
      if (args.method === 'gpu_processes') return { runtime_status: 'active', processes: [{ pid: 500, kind: 'G', name: 'WebKitWebProces', used_mib: 90, killable: true, start_time: 1 }] };
      if (args.method === 'status') return { outputs: [], brightness_pct: 70, volume: [40, false], mic: [50, false], audio_reactive: false };
      return { message: 'tamam', brightness_pct: args.params.percent };
    }
    if (cmd === 'own_pids') return [500, 501];
    if (cmd === 'processes') return { total: 1, processes: [{ pid: 501, start_time: 5, name: 'WebKitNetworkPr', cpu_pct: 1, rss: 1e7 }] };
    if (cmd === 'sleep_snapshot') return { time: 1, stats: {}, battery: null };
    if (cmd === 'sleep_baseline' || cmd === 'keymap') return null;
    if (cmd === 'app_info') return {};
    throw new Error(`test: bilinmeyen komut ${cmd}`);
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

const { app, start, errorText } = await import('../lib/state.svelte.js');
const { kb, resetKeyboard } = await import('../lib/keyboard/store.svelte.js');
const App = (await import('../App.svelte')).default;
const Display = (await import('../lib/pages/Display.svelte')).default;
const Cooling = (await import('../lib/pages/Cooling.svelte')).default;
const Keyboard = (await import('../lib/pages/Keyboard.svelte')).default;
const Modes = (await import('../lib/system/Modes.svelte')).default;
const General = (await import('../lib/system/General.svelte')).default;
const Care = (await import('../lib/system/Care.svelte')).default;

const settle = async () => {
  for (let i = 0; i < 4; i++) {
    await new Promise((r) => setTimeout(r, 0));
    await tick();
  }
};
const release = async () => {
  while (gate?.length) {
    gate.shift()();
    await settle();
  }
};
const button = (c, text) => [...c.querySelectorAll('button')].find((b) => b.textContent.trim() === text);
const range = (c, label) => c.querySelector(`input[aria-label="${label}"]`);
const set = async (input, value) => {
  await fireEvent.input(input, { target: { value: String(value) } });
  await fireEvent.change(input);
  await settle();
};
const params = (cmd, method) => calls.filter(([c, a]) => c === cmd && a.method === method).map(([, a]) => a.params);

beforeEach(() => {
  calls.length = 0;
  last = {};
  document_ = { schema: 3, profiles: {}, automation: { startup: null, ac: null, battery: null, apps: [] } };
  failCaps = 0;
  gate = null;
  effectReply = null;
  resetKeyboard();
  Object.assign(app, { connected: true, snap: snap(), caps: goodCaps, policy: null, session: null, view: 'home', pending: {}, toasts: [], coolingDraft: null });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe('tam hız düğmesi', () => {
  const show = async (reason, mode, extra = {}) => {
    const s = snap({ t: Date.now() + 60000 }); // start() üstüne yazmasın
    s.authority.reason = reason;
    s.fans.mode = { value: mode, age_ms: 0 };
    Object.assign(s.authority, extra);
    app.snap = s;
    const { container } = render(App);
    await settle();
    return container.querySelector('.maxfan');
  };

  it('yalnız kullanıcı istediyse basılıdır', async () => {
    const b = await show('maksimum fan', 'boost');
    expect([b.getAttribute('aria-pressed'), b.disabled, b.hasAttribute('title')]).toEqual(['true', false, false]);
  });

  it.each([
    ['ısı koruması', 'boost', { guard_active: true }],
    ['fan durması', 'boost', {}],
  ])('%s tam hıza almışsa kapalıdır ve eğri silinmez', async (_, mode, extra) => {
    const b = await show('fan eğrisi', mode, extra);
    expect([b.getAttribute('aria-pressed'), b.disabled]).toEqual(['false', true]);
    expect(b.title).toContain('Koruma');
  });
});

it('yetenek okuması başarısız olursa yeniden denenir', async () => {
  vi.useFakeTimers();
  failCaps = 1;
  app.caps = null;
  await start();
  await vi.advanceTimersByTimeAsync(100);
  expect(app.caps).toBeNull();
  await vi.advanceTimersByTimeAsync(3500);
  expect(app.caps).toEqual(goodCaps);
});

it('sunucunun kendi cümlesi genel kalıbın yerine gösterilir', () => {
  expect(errorText({ code: -32003, message: 'Turbo yalnız prizde kullanılır.' })).toBe('Turbo yalnız prizde kullanılır.');
  expect(errorText({ code: -32001, message: 'süreç yok' })).toBe('Süreç yok');
  expect(errorText({ code: -32001, message: 'denied' })).toContain('Yetki verilmedi');
});

describe('sürgüler: yolda tek çağrı, son değer kazanır', () => {
  it('ekran parlaklığı, en az 5', async () => {
    app.session = { outputs: [], brightness_pct: 70 };
    const { container } = render(Display);
    await settle();
    const input = range(container, 'Parlaklık');
    expect(input.min).toBe('5');
    gate = [];
    for (const v of [20, 30, 40]) await set(input, v);
    expect(params('session_call', 'set_brightness')).toEqual([{ percent: 20 }]);
    await release();
    expect(params('session_call', 'set_brightness')).toEqual([{ percent: 20 }, { percent: 40 }]);
  });

  it('hoparlör sesi', async () => {
    app.session = { volume: [40, false], mic: [50, false] };
    const { container } = render(General);
    await settle();
    gate = [];
    for (const v of [10, 20, 30]) await set(range(container, 'Hoparlör'), v);
    await release();
    expect(params('session_call', 'set_volume')).toEqual([{ percent: 10 }, { percent: 30 }]);
  });

  it('işlemci hız sınırı: yoldayken seçilen değer düşmez', async () => {
    const { container } = render(Cooling);
    await settle();
    gate = [];
    for (const v of [3000, 3500, 4000]) await set(range(container, 'İşlemci en yüksek hız'), v);
    await release();
    expect(params('daemon_call', 'profile').map((p) => p.settings.cpu_max_mhz)).toEqual([3000, 4000]);
  });
});

it('uygulanmamış soğutma taslağı sayfa değişince kalır', async () => {
  const first = render(Cooling);
  await settle();
  await fireEvent.click(button(first.container, 'Elle'));
  await settle();
  first.unmount();
  const { container } = render(Cooling);
  await settle();
  expect(container.textContent).toContain('Değişiklik henüz uygulanmadı.');
});

describe('modu kaydet', () => {
  const save = async () => {
    app.policy = { document: structuredClone(document_), last };
    const { container } = render(Modes);
    await settle();
    await fireEvent.input(container.querySelector('form input'), { target: { value: 'Yeni' } });
    await fireEvent.submit(container.querySelector('form'));
    await settle();
    return params('daemon_call', 'configure')[0].document.profiles.Yeni;
  };

  it('istenen değerleri yazar (0 sınırsız kalır); renksiz parlaklık yazılmaz', async () => {
    last = { cpu_max_mhz: 0, gpu_max_mhz: 0, boost_enabled: false, cpu_epp: 'power', power_profile: 'power-saver', brightness: 40 };
    const saved = await save();
    expect(saved).toEqual({ ...last, brightness: undefined, fan: { mode: 'auto' } });
    expect(saved).not.toHaveProperty('brightness');
  });

  it('hiç istenmemiş değer canlı okumadan, renk parlaklığıyla birlikte', async () => {
    last = { rgb: [1, 2, 3], brightness: 40 };
    const saved = await save();
    expect(saved).toMatchObject({ rgb: [1, 2, 3], brightness: 40, boost_enabled: true, cpu_max_mhz: 5300 });
  });
});

describe('bu uygulamanın süreçleri kapatılamaz', () => {
  it('ekran kartı belleği', async () => {
    app.session = { outputs: [] };
    const { container } = render(Display);
    await settle();
    expect(container.textContent).toContain('Bu uygulama');
    expect(button(container, 'Kapat')).toBeUndefined();
  });

  it('bakım süreç listesi', async () => {
    app.session = {};
    const { container } = render(Care);
    await settle();
    expect(container.querySelector('tr[data-pid="501"]').textContent).toContain('Bu uygulama');
    expect(button(container, 'Kapat')).toBeUndefined();
  });
});

describe('klavye', () => {
  it('önizleme odak gidince ve 20 sn girdisiz kalınca durur, girdiyle sürer', async () => {
    effectReply = { kind: 'wave', speed: 5 };
    vi.useFakeTimers();
    const { container } = render(Keyboard);
    await vi.advanceTimersByTimeAsync(100);
    const moving = () => !!container.querySelector('.kb.wave');
    expect(moving()).toBe(true);
    await fireEvent.blur(window);
    expect(moving()).toBe(false);
    await fireEvent.focus(window);
    expect(moving()).toBe(true);
    await vi.advanceTimersByTimeAsync(21000);
    expect(moving()).toBe(false);
    await fireEvent.pointerMove(window);
    expect(moving()).toBe(true);
  });

  it('efekt seçici meşgulken kapanmaz (odak kalır)', async () => {
    const { container } = render(Keyboard);
    await settle();
    kb.busy = 1;
    await tick();
    expect(button(container, 'Nefes').disabled).toBe(false);
  });

  it('eşleştirmeden sonra ses efekti yakalamasıyla geri gelir', async () => {
    app.session = { audio_reactive: true };
    const { container } = render(Keyboard);
    await settle();
    await fireEvent.click(button(container, 'Eşleştirmeyi başlat'));
    await settle();
    await fireEvent.click(button(container, 'Vazgeç'));
    await settle();
    expect(params('daemon_call', 'rgb_effect').at(-1)).toEqual({ effect: { kind: 'audio_reactive' } });
    expect(params('session_call', 'audio_reactive')).toEqual([{ enabled: true }]);
  });
});

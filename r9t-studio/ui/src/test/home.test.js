// Ana ekran: null değer 0 °C görünmez; mod yalnız tık/Enter ile uygulanır.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, cleanup, fireEvent } from '@testing-library/svelte';
import { tick } from 'svelte';
import { snap, unavailableCaps, goodCaps } from './fixtures.js';

const calls = [];
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd, args = {}) => {
    calls.push([cmd, args]);
    if (cmd === 'daemon_call') {
      if (args.method === 'policy') return { last: {} };
      return { message: 'tamam' };
    }
    throw new Error(`test: bilinmeyen komut ${cmd}`);
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

const { app } = await import('../lib/state.svelte.js');
const { prefs } = await import('../lib/prefs.svelte.js');
const Home = (await import('../lib/pages/Home.svelte')).default;

const preset = (key, name, group, boost) => ({ key, name, short: 'kısa', description: 'açıklama', group, settings: { boost_enabled: boost } });
const presets = [
  preset('library', 'Fısıltı', 'daily', false),
  preset('quiet', 'Sessiz', 'daily', false),
  preset('daily_cool', 'Günlük', 'daily', false),
  preset('gaming_cool', 'Serin', 'game', false),
  preset('turbo', 'Turbo', 'game', true),
];
const caps = (base) => ({ ...base, thermal_presets: presets });

const STATES = {
  'bağlantı yok': () => Object.assign(app, { connected: false, snap: null, caps: null, policy: null }),
  'sensörler null': () => Object.assign(app, { connected: true, snap: snap({ empty: true }), caps: caps(goodCaps), policy: null }),
  'probe okunamadı': () => Object.assign(app, { connected: true, snap: snap(), caps: caps(unavailableCaps), policy: null }),
  'tam veri': () => Object.assign(app, { connected: true, snap: snap(), caps: caps(goodCaps), policy: null }),
};

const applied = () => calls.filter(([c, a]) => c === 'daemon_call' && a.method === 'thermal_preset');
const radio = (c, key) => c.querySelector(`[data-key="${key}"]`);
const settle = () => new Promise((r) => setTimeout(r, 20));

beforeEach(() => {
  calls.length = 0;
  app.pending = {};
  app.toasts = [];
});
afterEach(() => {
  cleanup();
  prefs.eye = true;
  vi.restoreAllMocks();
});

describe('Ana ekran', () => {
  it.each(Object.keys(STATES))('%s durumunda render olur', async (state) => {
    STATES[state]();
    const { container } = render(Home);
    await tick();
    expect(container.textContent).toContain('Son 5 dakika');
    if (state === 'sensörler null' || state === 'bağlantı yok') {
      expect(container.textContent).not.toMatch(/(^|[^\d.])0(\.0)?\s*°C/);
    }
  });

  it('mod tıklanınca bir kez uygulanır; seçim sunucudan gelir', async () => {
    STATES['tam veri']();
    const { container } = render(Home);
    await tick();
    await fireEvent.click(radio(container, 'quiet'));
    await settle();
    expect(applied()).toEqual([['daemon_call', { method: 'thermal_preset', params: { preset: 'quiet' } }]]);
    expect(radio(container, 'quiet').getAttribute('aria-checked')).toBe('false');
    const s = snap();
    s.authority.active_profile = 'quiet';
    app.snap = s;
    await tick();
    expect(radio(container, 'quiet').getAttribute('aria-checked')).toBe('true');
  });

  it('ok tuşları yalnız odağı taşır', async () => {
    STATES['tam veri']();
    const { container } = render(Home);
    await tick();
    radio(container, 'library').focus();
    const group = container.querySelector('[aria-label="Mod"]');
    await fireEvent.keyDown(group, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(radio(container, 'quiet'));
    await fireEvent.keyDown(group, { key: 'ArrowUp' });
    expect(document.activeElement).toBe(radio(container, 'library'));
    await settle();
    expect(applied()).toHaveLength(0);
  });

  it('pilde Turbo devre dışı ve nedeni yazılı', async () => {
    STATES['tam veri']();
    const s = snap();
    s.power.ac_online = { value: false, age_ms: 100 };
    app.snap = s;
    const { container } = render(Home);
    await tick();
    expect(radio(container, 'turbo').disabled).toBe(true);
    expect(radio(container, 'turbo').title).toMatch(/prizde/);
    expect(radio(container, 'quiet').disabled).toBe(false);
  });

  it('kayıtlı mod etkinse adı gösterilir', async () => {
    STATES['tam veri']();
    const s = snap();
    s.authority.active_profile = 'Oyun, Serin';
    app.snap = s;
    const { container } = render(Home);
    await tick();
    expect(container.textContent).toContain('Oyun, Serin');
    expect(container.querySelector('[role="radio"][aria-checked="true"][data-key]')).toBeNull();
  });

  it('tuval bağlamı yoksa hata vermez; göz kapalıyken tuval yoktur', async () => {
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
    STATES['tam veri']();
    const { container } = render(Home);
    await tick();
    await fireEvent.click(radio(container, 'quiet'));
    await fireEvent.pointerMove(window, { clientX: 10, clientY: 10 });
    expect(container.querySelector('canvas')).not.toBeNull();
    cleanup();
    prefs.eye = false;
    const plain = render(Home);
    await tick();
    expect(plain.container.querySelector('canvas')).toBeNull();
  });
});

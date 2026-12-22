// Ekran: yenileme hızı, parlaklık, pilde düşük Hz ve ekran kartı belleği
// (süreçler ada göre toplu, en büyükten; kapatma onaysız olmaz).
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, cleanup, fireEvent } from '@testing-library/svelte';
import { tick } from 'svelte';
import { snap, unavailableCaps, goodCaps } from './fixtures.js';

const PROCS = [
  { pid: 10, kind: 'G', name: 'Hyprland', used_mib: 255, killable: false, start_time: 1 },
  { pid: 11, kind: 'C', name: 'pc-eye', used_mib: 514, killable: true, start_time: 1 },
  { pid: 12, kind: 'C', name: 'pc-eye', used_mib: 774, killable: true, start_time: 2 },
  { pid: 13, kind: 'C', name: 'pc-eye', used_mib: 514, killable: true, start_time: 3 },
  { pid: 14, kind: 'C', name: 'mpvpaper', used_mib: 777, killable: true, start_time: 4 },
  { pid: 14, kind: 'G', name: 'mpvpaper', used_mib: 777, killable: true, start_time: 4 },
];
const calls = [];
const session = {
  outputs: [{ name: 'eDP-1', width: 2560, height: 1600, refresh_hz: 300, available_hz: [48, 240, 300] }],
  brightness_pct: 70,
  low_hz_on_battery: false,
  hz_policy: 'kapalı',
};
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd, args = {}) => {
    calls.push([cmd, args]);
    if (cmd === 'daemon_call') return { message: 'tamam' };
    if (cmd === 'session_call') {
      if (args.method === 'gpu_processes') return { runtime_status: 'active', processes: PROCS };
      if (args.method === 'status') return session;
      return { message: 'tamam', brightness_pct: args.params.percent };
    }
    throw new Error(`test: bilinmeyen komut ${cmd}`);
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

const { app } = await import('../lib/state.svelte.js');
const { prefs } = await import('../lib/prefs.svelte.js');
const Display = (await import('../lib/pages/Display.svelte')).default;

function full() {
  const s = snap();
  s.gpu.vram_used_mib = { value: 7596, age_ms: 0 };
  s.gpu.vram_total_mib = { value: 8151, age_ms: 0 };
  return s;
}
const settle = async () => {
  for (let i = 0; i < 4; i++) {
    await new Promise((r) => setTimeout(r, 0));
    await tick();
  }
};
async function start(sess = session) {
  Object.assign(app, { connected: true, snap: full(), caps: goodCaps, policy: null, session: sess });
  const c = render(Display).container;
  await settle();
  return c;
}
const sessionCalls = (method) => calls.filter(([c, a]) => c === 'session_call' && a.method === method).map(([, a]) => a.params);
const button = (c, name) => [...c.querySelectorAll('button')].find((b) => b.textContent.trim() === name);
const rows = (c) => [...c.querySelectorAll('.grp > .li')];
const lowSwitch = (c) => c.querySelector('[aria-label="Pilde 48 Hz\'e düş"]');

beforeEach(() => {
  calls.length = 0;
  app.pending = {};
  app.toasts = [];
});
afterEach(cleanup);

const STATES = {
  'bağlantı yok': () => Object.assign(app, { connected: false, snap: null, caps: null, policy: null, session: null }),
  'sensörler null': () => Object.assign(app, { connected: true, snap: snap({ empty: true }), caps: goodCaps, policy: null, session: null }),
  'probe okunamadı': () => Object.assign(app, { connected: true, snap: snap(), caps: unavailableCaps, policy: null, session }),
  'tam veri': () => Object.assign(app, { connected: true, snap: snap(), caps: goodCaps, policy: null, session }),
};

describe('Ekran', () => {
  it.each(Object.keys(STATES))('%s durumunda render olur, 0 °C göstermez', async (state) => {
    STATES[state]();
    const { container } = render(Display);
    await settle();
    expect(container.textContent).toContain('Ekran kartı belleği');
    expect(container.textContent).not.toMatch(/(^|[^\d.])0(\.0)?\s*°C/);
  });

  it('süreçleri PID ve ada göre toplar, en büyükten sıralar; parçalar kullanılan belleği verir', async () => {
    const c = await start();
    expect(rows(c).map((r) => r.querySelector('.name').textContent.trim())).toEqual(['pc-eye ×3', 'mpvpaper', 'Hyprland']);
    expect(rows(c)[0].textContent).toContain('1.802 MB');
    expect(rows(c)[1].textContent).toContain('777 MB'); // C+G tek süreç
    expect(rows(c)[2].textContent).toContain('Korunur');
    const mib = [...c.querySelectorAll('.stk i[data-mib]')].map((i) => Number(i.dataset.mib));
    expect(mib.reduce((a, b) => a + b, 0)).toBe(7596);
    expect(c.textContent).toContain('7,4 / 8 GB dolu');
  });

  it('kapatma onay ister; pid ve start_time gönderilir', async () => {
    const c = await start();
    await fireEvent.click(button(c, 'Kapat'));
    await settle();
    expect(sessionCalls('kill_process')).toEqual([]);
    await fireEvent.click(button(c, 'Evet, kapat'));
    await settle();
    expect(sessionCalls('kill_process')).toEqual([{ pid: 14, start_time: 4 }]);
  });

  it('grup körlemesine kapatılmaz: açılır ve her süreç ayrı seçilir', async () => {
    const c = await start();
    expect(rows(c)[0].textContent).not.toContain('Kapat');
    await fireEvent.click(button(c, 'Seç'));
    const sub = [...c.querySelectorAll('.sub .li')];
    expect(sub.map((r) => r.querySelector('.name').textContent.match(/\d+/)[0])).toEqual(['12', '11', '13']);
    await fireEvent.click(sub[1].querySelector('button'));
    await settle();
    await fireEvent.click(button(c, 'Evet, kapat'));
    await settle();
    expect(sessionCalls('kill_process')).toEqual([{ pid: 11, start_time: 1 }]);
  });

  it('yenileme hızı seçimi oturum ajanına gider', async () => {
    const c = await start();
    await fireEvent.click(button(c, '240 Hz'));
    await settle();
    expect(sessionCalls('set_refresh_rate')).toEqual([{ output: 'eDP-1', hz: 240 }]);
  });

  it('parlaklık yalnız bırakınca bir kez gönderilir', async () => {
    const c = await start();
    const input = c.querySelector('input[aria-label="Parlaklık"]');
    await fireEvent.input(input, { target: { value: '30' } });
    await fireEvent.input(input, { target: { value: '45' } });
    expect(sessionCalls('set_brightness')).toEqual([]);
    await fireEvent.change(input);
    await settle();
    expect(sessionCalls('set_brightness')).toEqual([{ percent: 45 }]);
  });

  it('pilde düşük Hz r9t-session’a set_low_hz yollar, politika belgesine yazmaz', async () => {
    const c = await start();
    await fireEvent.click(lowSwitch(c));
    await settle();
    expect(sessionCalls('set_low_hz')).toEqual([{ enabled: true }]);
    expect(sessionCalls('status')).toHaveLength(1);
    expect(calls.filter(([cmd]) => cmd === 'daemon_call')).toEqual([]);
  });

  it('alan ya da oturum yoksa anahtar gerekçesiyle kapalı', async () => {
    const { low_hz_on_battery, ...old } = session;
    let c = await start(old);
    expect(lowSwitch(c).disabled).toBe(true);
    expect(lowSwitch(c).title).toContain('bildirmiyor');
    cleanup();
    c = await start(null);
    const sw = c.querySelector('[aria-label="Pilde 60 Hz\'e düş"]');
    expect(sw.disabled).toBe(true);
    expect(sw.title).toContain('r9t-session');
  });

  it('power-watch yönetirken bunu söyler', async () => {
    const c = await start({ ...session, hz_policy: "power-watch.sh çalışıyor; Hz'e dokunulmuyor" });
    expect(c.textContent).toContain('power-watch betiği yönetiyor');
  });

  it('göz tercihleri prefs üzerine yazar', async () => {
    const c = await start();
    await fireEvent.click(button(c, 'Çizgi'));
    expect(prefs.look).toBe(1);
    await fireEvent.click(c.querySelector('[aria-label="Gözü ana ekranda göster"]'));
    await settle();
    expect(prefs.eye).toBe(false);
    expect(c.querySelector('[aria-label="Göz fareyi izlesin"]').disabled).toBe(true);
    prefs.eye = true;
    prefs.look = 2;
  });
});

// Soğutma: taslak anlık görüntülerle ezilmez, Uygula tek ve doğru yük yollar,
// hız sürgüleri yalnız bırakınca gönderir, null 0 °C görünmez.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, cleanup, fireEvent } from '@testing-library/svelte';
import { tick } from 'svelte';
import { snap, unavailableCaps, goodCaps } from './fixtures.js';

const calls = [];
let policy = null;
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd, args = {}) => {
    calls.push([cmd, args]);
    if (cmd === 'daemon_call') {
      if (args.method === 'policy') return policy;
      return { message: 'tamam' };
    }
    throw new Error(`test: bilinmeyen komut ${cmd}`);
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

const { app } = await import('../lib/state.svelte.js');
const Cooling = (await import('../lib/pages/Cooling.svelte')).default;

const STATES = {
  'bağlantı yok': () => Object.assign(app, { connected: false, snap: null, caps: null, policy: null }),
  'sensörler null': () => Object.assign(app, { connected: true, snap: snap({ empty: true }), caps: goodCaps, policy: null }),
  'probe okunamadı': () => Object.assign(app, { connected: true, snap: snap(), caps: unavailableCaps, policy: null }),
  'tam veri': () => Object.assign(app, { connected: true, snap: snap(), caps: goodCaps, policy: null }),
};

let time = 1000;
function live(reason = 'EC otomatik', mode = 'auto') {
  const s = snap({ t: (time += 1000) });
  s.authority.reason = reason;
  s.fans.mode = { value: mode, age_ms: 0 };
  return s;
}
function start(reason, mode, last = {}) {
  policy = { last };
  Object.assign(app, { connected: true, snap: live(reason, mode), caps: goodCaps, policy });
  return render(Cooling).container;
}
const settle = async () => {
  await new Promise((r) => setTimeout(r, 0));
  await tick();
};
const button = (c, name) => [...c.querySelectorAll('button')].find((b) => b.textContent.trim() === name);
const click = async (c, name) => {
  await fireEvent.click(button(c, name));
  await settle();
};
const sent = () => calls.filter(([c, a]) => c === 'daemon_call' && a.method !== 'policy').map(([, a]) => [a.method, a.params]);
const range = (c, label) => c.querySelector(`input[aria-label="${label}"]`);
const points = (c) => [...c.querySelectorAll('.pt')].map((p) => p.getAttribute('aria-valuetext'));

beforeEach(() => {
  calls.length = 0;
  app.pending = {};
  app.coolingDraft = null;
  app.toasts = [];
});
afterEach(cleanup);

describe('Soğutma', () => {
  it.each(Object.keys(STATES))('%s durumunda render olur, 0 °C göstermez', async (state) => {
    STATES[state]();
    const { container } = render(Cooling);
    await settle();
    expect(container.textContent).toContain('Soğutma');
    if (state === 'sensörler null' || state === 'bağlantı yok') expect(container.textContent).not.toMatch(/(^|[^\d.])0(\.0)?\s*°C/);
  });

  it('sekme seçmek yalnız düzenleyiciyi değiştirir; Geri al etkin olana döner', async () => {
    const c = start();
    await click(c, 'Eğri');
    expect(c.querySelector('.pt')).not.toBeNull();
    expect(sent()).toEqual([]);
    await click(c, 'Geri al');
    expect(c.querySelector('.pt')).toBeNull();
    expect(c.textContent).toContain('Otomatik kullanılıyor.');
  });

  it('hazır eğri fan_preset olarak bir kez gönderilir', async () => {
    const c = start();
    await click(c, 'Eğri');
    await click(c, 'Serin');
    const apply = button(c, 'Uygula');
    fireEvent.click(apply);
    fireEvent.click(apply);
    await settle();
    expect(sent()).toEqual([['fan_preset', { preset: 'cool' }]]);
    expect(button(c, 'Uygula')).toBeUndefined();
  });

  it('düzenlenen eğri yeni anlık görüntülerde korunur ve noktalarıyla gönderilir', async () => {
    const c = start('fan eğrisi', 'manual', { fan: { mode: 'preset', preset: 'quiet' } });
    expect(points(c)[0]).toBe('60 °C, fan %25');
    await fireEvent.keyDown(c.querySelector('.pt'), { key: 'ArrowUp' });
    for (let i = 0; i < 3; i++) {
      app.snap = live('fan eğrisi', 'manual');
      app.policy = { last: { fan: { mode: 'preset', preset: 'quiet' } } };
      await settle();
    }
    expect(points(c)[0]).toBe('60 °C, fan %26');
    expect(c.textContent).toContain('Değişiklik henüz uygulanmadı.');
    await click(c, 'Uygula');
    expect(sent()).toEqual([['curve', { points: [[60, 26], [70, 30], [78, 50], [85, 100]], interpolation: 'linear' }]]);
  });

  it('eğriyi yumuşat monotone_cubic gönderir', async () => {
    const c = start();
    await fireEvent.click(c.querySelector('[aria-label="Eğriyi yumuşat"]'));
    await settle();
    await click(c, 'Uygula');
    expect(sent()).toEqual([['curve', { points: [[45, 50], [60, 60], [75, 80], [85, 100]], interpolation: 'monotone_cubic' }]]);
  });

  it('nokta sağ tıkla silinir, geçersiz eğri uygulanamaz; canlı işaretler görünür', async () => {
    const c = start('fan eğrisi', 'manual');
    expect(c.querySelector('[data-mark="cpu"]')).not.toBeNull();
    expect(c.querySelector('[data-mark="gpu"]')).not.toBeNull();
    const all = c.querySelectorAll('.pt');
    await fireEvent.contextMenu(all[all.length - 1]);
    await settle();
    expect(c.querySelectorAll('.pt').length).toBe(3);
    expect(c.querySelector('[role="alert"]').textContent).toContain('%100');
    expect(button(c, 'Uygula').disabled).toBe(true);
  });

  it('elle hızlar etkin değerden başlar ve tek yükle gönderilir', async () => {
    const c = start('manuel %40/%45', 'manual');
    const cpu = range(c, 'İşlemci fanı');
    expect(cpu.value).toBe('40');
    expect(cpu.min).toBe('25');
    await fireEvent.input(cpu, { target: { value: '70' } });
    app.snap = live('manuel %40/%45', 'manual');
    await settle();
    expect(cpu.value).toBe('70');
    await click(c, 'Uygula');
    expect(sent()).toEqual([['manual', { cpu: 70, gpu: 45 }]]);
  });

  it('sıcaklık hedefi gönderilir ve etkinken her sekmeden durdurulabilir', async () => {
    const c = start();
    await click(c, 'Hedef sıcaklık');
    await fireEvent.input(range(c, 'İşlemci en çok'), { target: { value: '70' } });
    await click(c, 'Uygula');
    expect(sent()).toEqual([['temperature_target', { cpu: 70, gpu: 75 }]]);
    app.snap = live('sıcaklık hedefi', 'manual');
    await settle();
    await click(c, 'Eğri');
    calls.length = 0;
    await click(c, 'Hedefi durdur');
    expect(sent()).toEqual([['temperature_target_stop', {}]]);
  });

  it('tam hız etkinken söyler; Otomatik seçip uygulamak auto yollar', async () => {
    const c = start('maksimum fan', 'boost');
    expect(c.textContent).toContain('Fanlar tam hızda.');
    await click(c, 'Otomatik');
    await click(c, 'Uygula');
    expect(sent()).toEqual([['auto', {}]]);
  });

  it('hız sürgüsü yalnız bırakınca gönderir, en sağ 0 (sınırsız) olur', async () => {
    const c = start('EC otomatik', 'auto', { gpu_max_mhz: 0 });
    const cpu = range(c, 'İşlemci en yüksek hız');
    await fireEvent.input(cpu, { target: { value: '3000' } });
    await fireEvent.input(cpu, { target: { value: '2600' } });
    expect(sent()).toEqual([]);
    expect(cpu.getAttribute('aria-valuetext')).toBe('2.600 MHz');
    await fireEvent.change(cpu);
    await settle();
    expect(sent()).toEqual([['profile', { settings: { cpu_max_mhz: 2600 } }]]);
    calls.length = 0;
    const gpu = range(c, 'Ekran kartı en yüksek hız');
    expect(gpu.getAttribute('aria-valuetext')).toBe('Sınırsız');
    await fireEvent.input(gpu, { target: { value: gpu.max } });
    await fireEvent.change(gpu);
    await settle();
    expect(sent()).toEqual([['profile', { settings: { gpu_max_mhz: 0 } }]]);
  });

  it('gölge modunda denetimler kapalı', async () => {
    Object.assign(app, { connected: true, snap: live(), caps: { ...goodCaps, mode: 'shadow' }, policy: null });
    const { container } = render(Cooling);
    await settle();
    expect(button(container, 'Eğri').disabled).toBe(true);
    expect(range(container, 'İşlemci en yüksek hız').disabled).toBe(true);
  });
});

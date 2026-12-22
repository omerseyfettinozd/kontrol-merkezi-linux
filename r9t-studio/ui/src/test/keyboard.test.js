// Klavye sayfası: düzen verisi, boya → uygula yükü, efekt sırası, eşleştirme sihirbazı.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, cleanup, fireEvent } from '@testing-library/svelte';
import { tick } from 'svelte';
import { snap, unavailableCaps, goodCaps } from './fixtures.js';

const calls = [];
let failMap = false;
let idle = 5;
let effectReply = {};
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd, args = {}) => {
    calls.push([cmd, args]);
    if (cmd === 'daemon_call') {
      if (args.method === 'rgb_state') return { colors: Array.from({ length: 126 }, () => [10, 20, 30]), brightness: 20, max: 50, ...effectReply };
      if (args.method === 'policy') return { last: {} };
      if (args.method === 'rgb_map' && failMap) throw { code: -32003, message: 'meşgul' };
      return { message: 'tamam' };
    }
    if (cmd === 'session_call') {
      if (args.method === 'set_idle_timeout') idle = args.params.seconds;
      return args.method === 'status' ? { audio_reactive: false, idle_timeout_s: idle } : {};
    }
    if (cmd === 'keymap') return null;
    if (cmd === 'save_keymap') return { verified: false, calibrated_count: args.keys.filter(Boolean).length, keys: args.keys.map((label) => ({ label })) };
    throw new Error(`test: bilinmeyen komut ${cmd}`);
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

const { app } = await import('../lib/state.svelte.js');
const { kb, resetKeyboard, seed } = await import('../lib/keyboard/store.svelte.js');
const L = await import('../lib/keyboard/layout.js');
const Page = (await import('../lib/pages/Keyboard.svelte')).default;

const STATES = {
  'bağlantı yok': () => Object.assign(app, { connected: false, snap: null, caps: null, policy: null, session: null }),
  'sensörler null': () => Object.assign(app, { connected: true, snap: snap({ empty: true }), caps: goodCaps, policy: null, session: null }),
  'probe okunamadı': () => Object.assign(app, { connected: true, snap: snap(), caps: unavailableCaps, policy: null, session: null }),
  'tam veri': () => Object.assign(app, { connected: true, snap: snap(), caps: goodCaps, policy: null, session: { audio_reactive: false, idle_timeout_s: 5 } }),
};

const settle = async () => {
  await new Promise((r) => setTimeout(r, 20));
  await tick();
};
const sent = (method) => calls.filter(([c, a]) => c === 'daemon_call' && a.method === method).map(([, a]) => a.params);
const button = (c, text) => [...c.querySelectorAll('button')].find((b) => b.textContent.trim() === text);
const key = (c, id) => c.querySelector(`[data-id="${id}"]`);
const open = async (state = 'tam veri') => {
  STATES[state]();
  const r = render(Page);
  await settle();
  return r;
};

beforeEach(() => {
  calls.length = 0;
  failMap = false;
  idle = 5;
  effectReply = {};
  app.pending = {};
  app.toasts = [];
  resetKeyboard();
});
afterEach(() => cleanup());

describe('düzen', () => {
  it('102 tuş, benzersiz kısa kimlik, çakışmasız ve sınır içinde', () => {
    expect(L.KEYS).toHaveLength(102);
    expect(new Set(L.KEYS.map((k) => k.id)).size).toBe(102);
    for (const k of L.KEYS) {
      expect(k.id.length).toBeLessThanOrEqual(24);
      expect(k.name).toBeTruthy();
      if (k.icon) expect(L.ICONS[k.icon]).toBeTruthy();
    }
    const e = 1e-6;
    const all = L.KEYS.flatMap((k) => L.rects(k).map((r) => [k.id, ...r]));
    for (const [id, x, y, w, h] of all) {
      expect(x >= 0 && y >= 0 && x + w + 2 * L.KX <= L.KW + e && y + h + 2 * L.KY <= L.KH + e, id).toBe(true);
    }
    const overlaps = [];
    all.forEach(([a, x, y, w, h], i) => {
      for (const [b, X, Y, W, H] of all.slice(i + 1)) {
        if (a !== b && x + w > X + e && X + W > x + e && y + h > Y + e && Y + H > y + e) overlaps.push(`${a}/${b}`);
      }
    });
    expect(overlaps).toEqual([]);
  });

  it('tahmini eşleme her tuşa ayrı kanal verir ve sabittir', () => {
    const m = L.mapping(null);
    expect(m.verified).toBe(false);
    expect(m.channels.size).toBe(102);
    expect(new Set([...m.channels.values()].flat()).size).toBe(102);
    expect(m.idOf).toEqual(L.mapping({ verified: false, keys: [] }).idOf);
    // En alt sıra kanal satırı 0.
    expect(m.channels.get('ctrl_l')[0]).toBeLessThan(21);
    expect(m.channels.get('esc')[0]).toBeGreaterThanOrEqual(105);
  });

  it('doğrulanmış harita kullanıcı kanallarını kullanır', () => {
    const keys = Array.from({ length: 126 }, (_, i) => ({ label: i === 7 ? 'a' : null }));
    const m = L.mapping({ verified: true, keys });
    expect(m.verified).toBe(true);
    expect(m.channels.get('a')).toEqual([7]);
    expect(m.channels.has('b')).toBe(false);
  });
});

describe('Klavye sayfası', () => {
  it.each(Object.keys(STATES))('%s durumunda render olur', async (state) => {
    const { container } = await open(state);
    expect(container.textContent).toContain('Klavyeye uygula');
    expect(container.textContent).not.toMatch(/(^|[^\d.])0(\.0)?\s*°C/);
    if (state === 'bağlantı yok' || state === 'probe okunamadı') {
      expect(key(container, 'a').disabled).toBe(true);
      expect(button(container, 'Tümünü boya').disabled).toBe(true);
    }
  });

  it('boyayıp uygulayınca 126 renk ve doğru kanal gider', async () => {
    const { container } = await open();
    const apply = button(container, 'Klavyeye uygula');
    expect(apply.disabled).toBe(true);
    await fireEvent.click(key(container, 'a'));
    expect(sent('rgb_map')).toHaveLength(0);
    await fireEvent.click(apply);
    await settle();
    const [p] = sent('rgb_map');
    const ch = L.mapping(null).channels.get('a')[0];
    expect(p.colors).toHaveLength(126);
    expect(p.colors[ch]).toEqual([0xa8, 0x20, 0x2a]);
    expect(p.colors.filter((c) => c[0] === 10)).toHaveLength(125);
    expect(p.brightness).toBe(40);
    expect(apply.disabled).toBe(true);
  });

  it('sürükleme aradaki tuşları da boyar', async () => {
    const { container } = await open();
    document.elementFromPoint = (x) => key(container, x < 10 ? 'q' : x < 20 ? 'w' : 'e');
    await fireEvent.pointerDown(key(container, 'q'), { button: 0, clientX: 0, clientY: 0 });
    await fireEvent.pointerMove(window, { buttons: 1, clientX: 30, clientY: 0 });
    await fireEvent.pointerUp(window);
    delete document.elementFromPoint;
    const m = L.mapping(null);
    for (const id of ['q', 'w', 'e']) expect(kb.frame[m.channels.get(id)[0]]).toBe('#a8202a');
  });

  it('efekt: önce harita, sonra efekt; harita başarısızsa efekt yok', async () => {
    const { container } = await open();
    await fireEvent.click(key(container, 'a'));
    failMap = true;
    await fireEvent.click(button(container, 'Nefes'));
    await settle();
    expect(sent('rgb_effect')).toHaveLength(0);
    failMap = false;
    calls.length = 0;
    await fireEvent.click(button(container, 'Dalga'));
    await settle();
    const order = calls.filter(([c, a]) => c === 'daemon_call' && /^rgb_(map|effect)$/.test(a.method)).map(([, a]) => a.method);
    expect(order).toEqual(['rgb_map', 'rgb_effect']);
    expect(sent('rgb_effect')[0].effect).toEqual({ kind: 'wave', speed: 5, use_map: true });
  });

  it('sese göre seçilip bırakılınca oturum yakalaması açılıp kapanır', async () => {
    const { container } = await open();
    const audio = () => calls.filter(([c, a]) => c === 'session_call' && a.method === 'audio_reactive').map(([, a]) => a.params.enabled);
    await fireEvent.click(button(container, 'Sese göre'));
    await settle();
    expect(audio()).toEqual([true]);
    app.session = { audio_reactive: true };
    await tick();
    await fireEvent.click(button(container, 'Sabit'));
    await settle();
    expect(audio()).toEqual([true, false]);
    expect(sent('rgb_map')).toHaveLength(1);
  });

  it('boşta süresi r9t-session\'a yazılır, politikaya dokunulmaz', async () => {
    const { container } = await open();
    expect(button(container, '5 sn').getAttribute('aria-checked')).toBe('true');
    calls.length = 0;
    await fireEvent.click(button(container, '2 dk'));
    await settle();
    expect(calls.filter(([c]) => c === 'session_call')).toEqual([
      ['session_call', { method: 'set_idle_timeout', params: { seconds: 120 } }],
      ['session_call', { method: 'status', params: {} }],
    ]);
    expect(sent('configure')).toHaveLength(0);
    expect(button(container, '2 dk').getAttribute('aria-checked')).toBe('true');
  });

  it('oturum yoksa boşta süresi kapalıdır', async () => {
    const { container } = await open('sensörler null');
    expect(button(container, '30 sn').disabled).toBe(true);
  });
});

describe('servisin bildirdiği efekt', () => {
  const last = { rgb_map: Array.from({ length: 126 }, () => [200, 0, 0]) };

  it('efekt çalışırken ara kare değil son harita alınır; hız ve periyot da', async () => {
    STATES['tam veri']();
    app.policy = { last };
    effectReply = { effect: { kind: 'wave', speed: 8, use_map: true } };
    await seed();
    expect([kb.effect, kb.speed, kb.frame[0], kb.applied[0], kb.brightness]).toEqual(['wave', 8, '#c80000', '#c80000', 40]);
    effectReply = { effect: { kind: 'breathing', rgb: [1, 2, 3], period_ms: 5000, use_map: true } };
    app.policy = { last: { rgb: [0, 0, 0] } };
    await seed();
    expect([kb.effect, kb.period, kb.applied[0]]).toEqual(['breathing', 5000, '#c80000']);
  });

  it('sabit renkte (null) geri okunan kare alınır', async () => {
    STATES['tam veri']();
    app.policy = { last };
    kb.effect = 'wave';
    kb.applied = Array(126).fill('#000000');
    kb.frame = [...kb.applied];
    effectReply = { effect: null };
    await seed();
    expect([kb.effect, kb.frame[0]]).toEqual(['static', '#0a141e']);
  });

  it('adlar eşlenir; harita yoksa ara kare alınmaz', async () => {
    STATES['tam veri']();
    effectReply = { effect: { kind: 'thermal_gradient' } };
    await seed();
    expect([kb.effect, kb.applied, kb.frame[0]]).toEqual(['thermal', null, '#ffffff']);
  });
});

describe('eşleştirme', () => {
  const lit = (p) => p.colors.map((c, i) => (c[0] ? i : -1)).filter((i) => i >= 0);
  const restored = (p) => p.colors.every((c) => c[0] === 10 && c[2] === 30) && p.brightness === 40;
  const start = async () => {
    const r = await open();
    await fireEvent.click(button(r.container, 'Eşleştirmeyi başlat'));
    await settle();
    return r;
  };

  it('her adımda tek kanal yakar, kaydeder ve eski renkleri geri yükler', async () => {
    const { container } = await start();
    await fireEvent.click(key(container, 'ctrl_l'));
    await settle();
    await fireEvent.click(key(container, 'ctrl_l'));
    await settle();
    expect(container.textContent).toContain('buraya taşındı');
    await fireEvent.click(button(container, 'Hiçbiri yanmıyor'));
    await settle();
    expect(sent('rgb_map').map(lit)).toEqual([[0], [1], [2], [3]]);
    await fireEvent.click(button(container, 'Bitir ve kaydet'));
    await settle();
    const [, { keys }] = calls.find(([c]) => c === 'save_keymap');
    expect(keys).toHaveLength(126);
    expect(keys.slice(0, 3)).toEqual([null, 'ctrl_l', null]);
    expect(restored(sent('rgb_map').at(-1))).toBe(true);
    expect(button(container, 'Klavyeye uygula')).toBeTruthy();
  });

  it.each(['vazgeç', 'sayfadan ayrılma'])('%s: önceki kare geri gelir, kayıt yapılmaz', async (how) => {
    const { container, unmount } = await start();
    expect(sent('rgb_map').map(lit)).toEqual([[0]]);
    if (how === 'vazgeç') await fireEvent.click(button(container, 'Vazgeç'));
    else unmount();
    await settle();
    expect(sent('rgb_map')).toHaveLength(2);
    expect(restored(sent('rgb_map')[1])).toBe(true);
    expect(calls.some(([c]) => c === 'save_keymap')).toBe(false);
  });

  it('yakma hatasında çıkar ve geri yüklemeyi dener', async () => {
    failMap = true;
    const { container } = await start();
    expect(sent('rgb_map')).toHaveLength(2);
    expect(button(container, 'Klavyeye uygula')).toBeTruthy();
  });
});

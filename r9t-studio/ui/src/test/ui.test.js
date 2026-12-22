// Temel bileşenler, tercihler, mod yardımcıları ve eski görünüm adlarının eşlenmesi.
import { describe, it, expect, vi, afterEach } from 'vitest';
import { render, cleanup, fireEvent } from '@testing-library/svelte';
import { tick } from 'svelte';
import Switch from '../lib/ui/Switch.svelte';
import Segmented from '../lib/ui/Segmented.svelte';
import Slider from '../lib/ui/Slider.svelte';
import Confirm from '../lib/ui/Confirm.svelte';
import { modes, activeKey, mhz } from '../lib/modes.js';
import { app, goto } from '../lib/state.svelte.js';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe('Switch', () => {
  it('tersini bildirir, görünümü yalnız checked belirler', async () => {
    const onchange = vi.fn();
    const { getByRole } = render(Switch, { props: { checked: false, label: 'CPU boost', onchange } });
    const sw = getByRole('switch', { name: 'CPU boost' });
    await fireEvent.click(sw);
    expect(onchange).toHaveBeenCalledWith(true);
    expect(sw.getAttribute('aria-checked')).toBe('false');
  });

  it('devre dışıyken bildirmez', async () => {
    const onchange = vi.fn();
    const { getByRole } = render(Switch, { props: { checked: true, label: 'x', disabled: true, title: 'neden', onchange } });
    getByRole('switch').click();
    expect(onchange).not.toHaveBeenCalled();
    expect(getByRole('switch').title).toBe('neden');
  });
});

describe('Segmented', () => {
  const options = [
    { value: 'a', label: 'A' },
    { value: 'b', label: 'B', disabled: true },
    { value: 'c', label: 'C' },
  ];

  it('radiogroup; ok tuşları devre dışı seçeneği atlar ve başa döner', async () => {
    const onchange = vi.fn();
    const { getByRole, getAllByRole } = render(Segmented, { props: { options, value: 'a', label: 'Seçim', onchange } });
    expect(getByRole('radiogroup', { name: 'Seçim' })).toBeTruthy();
    const [a, , c] = getAllByRole('radio');
    expect([a.tabIndex, c.tabIndex]).toEqual([0, -1]);
    a.focus();
    await fireEvent.keyDown(a, { key: 'ArrowRight' });
    expect(document.activeElement).toBe(c);
    expect(onchange).toHaveBeenLastCalledWith('c');
    await fireEvent.keyDown(c, { key: 'ArrowRight' });
    expect(document.activeElement).toBe(a);
    expect(onchange).toHaveBeenLastCalledWith('a');
    await fireEvent.keyDown(a, { key: 'ArrowLeft' });
    expect(onchange).toHaveBeenLastCalledWith('c');
  });

  it('seçim yoksa ilk etkin seçenek sekme durağıdır', () => {
    const { getAllByRole } = render(Segmented, { props: { options, value: null, label: 'x' } });
    expect(getAllByRole('radio').map((b) => b.tabIndex)).toEqual([0, -1, -1]);
    expect(getAllByRole('radio').every((b) => b.getAttribute('aria-checked') === 'false')).toBe(true);
  });
});

describe('Slider', () => {
  it('biçimlenmiş değeri gösterir; input ve change ayrı bildirilir', async () => {
    const oninput = vi.fn();
    const onchange = vi.fn();
    const { getByRole, container } = render(Slider, {
      props: { value: 50, min: 0, max: 200, step: 1, label: 'Parlaklık', format: (v) => `%${v}`, oninput, onchange },
    });
    const range = getByRole('slider', { name: 'Parlaklık' });
    expect(container.querySelector('b').textContent).toBe('%50');
    expect(range.style.getPropertyValue('--f')).toBe('25%');
    await fireEvent.input(range, { target: { value: '150' } });
    expect(oninput).toHaveBeenCalledWith(150);
    expect(onchange).not.toHaveBeenCalled();
    expect(container.querySelector('b').textContent).toBe('%150');
    await fireEvent.change(range);
    expect(onchange).toHaveBeenCalledWith(150);
  });

  it('değer yoksa 0 uydurmaz', () => {
    const { container } = render(Slider, { props: { value: null, label: 'x' } });
    expect(container.querySelector('b').textContent).toBe('—');
  });
});

describe('Confirm', () => {
  const props = (onconfirm) => ({ label: 'Kapat', confirmLabel: 'Evet, kapat', onconfirm });

  it('ilk tık yalnız sorar, onay çağırır', async () => {
    const onconfirm = vi.fn();
    const { getByText, queryByText } = render(Confirm, { props: props(onconfirm) });
    await fireEvent.click(getByText('Kapat'));
    expect(onconfirm).not.toHaveBeenCalled();
    await fireEvent.click(getByText('Evet, kapat'), { detail: 2 });
    expect(onconfirm).not.toHaveBeenCalled();
    await fireEvent.click(getByText('Evet, kapat'), { detail: 1 });
    expect(onconfirm).toHaveBeenCalledOnce();
    await tick();
    expect(queryByText('Vazgeç')).toBeNull();
  });

  it('Vazgeç eski düğmeye döner ve odağı verir', async () => {
    const onconfirm = vi.fn();
    const { getByText, queryByText } = render(Confirm, { props: props(onconfirm) });
    await fireEvent.click(getByText('Kapat'));
    await fireEvent.click(getByText('Vazgeç'));
    await tick();
    expect(queryByText('Evet, kapat')).toBeNull();
    expect(document.activeElement).toBe(getByText('Kapat'));
    expect(onconfirm).not.toHaveBeenCalled();
  });
});

describe('prefs', () => {
  const load = async () => {
    vi.resetModules();
    return (await import('../lib/prefs.svelte.js')).prefs;
  };
  const storage = (initial) => {
    const m = new Map(initial == null ? [] : [['r9t-prefs', initial]]);
    vi.stubGlobal('localStorage', { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, String(v)) });
    return m;
  };

  it('varsayılanlar, kalıcılık ve geçersiz değerler', async () => {
    const m = storage(JSON.stringify({ look: 9, eye: false, light: 500 }));
    const p = await load();
    expect([p.look, p.eye, p.follow, p.light]).toEqual([2, false, true, 130]);
    p.look = 0;
    expect(JSON.parse(m.get('r9t-prefs')).look).toBe(0);
    expect((await load()).look).toBe(0);
  });

  it('localStorage hata verince varsayılanla çalışır', async () => {
    const fail = () => {
      throw new Error('kapalı');
    };
    vi.stubGlobal('localStorage', { getItem: fail, setItem: fail });
    const p = await load();
    expect([p.look, p.eye, p.follow, p.light]).toEqual([2, true, true, 100]);
    expect(() => (p.look = 1)).not.toThrow();
    expect(p.look).toBe(1);
  });
});

describe('modes.js', () => {
  it('sunucu sırasını korur', () => {
    const list = modes({ thermal_presets: [{ key: 'turbo', name: 'Turbo', group: 'game' }, { key: 'library', name: 'Fısıltı', group: 'daily' }] });
    expect(list.map((m) => m.key)).toEqual(['turbo', 'library']);
    expect(modes(null)).toEqual([]);
  });

  it('etkin profilden anahtar çıkarır', () => {
    const k = (p) => activeKey({ authority: { active_profile: p } });
    expect([k('senaryo:quiet'), k('senaryo:balanced'), k('senaryo:game'), k('senaryo:turbo'), k('sweet_spot')]).toEqual([
      'quiet', 'daily_cool', 'gaming_cool', 'turbo', 'sweet_spot',
    ]);
    expect([k('benim profilim'), k('senaryo:x'), k(null), activeKey(null)]).toEqual([null, null, null, null]);
  });

  it('MHz biçimi', () => {
    expect([mhz(2400), mhz(0), mhz(null)]).toEqual(['2.400 MHz', 'Sınırsız', '—']);
  });
});

describe('goto', () => {
  it('eski adları eşler', () => {
    expect(app.view).toBe('home');
    for (const [from, to] of [['performance', 'cooling'], ['hardware', 'system'], ['overview', 'home'], ['keyboard', 'keyboard'], ['display', 'display']]) {
      goto(from);
      expect(app.view).toBe(to);
    }
    expect(app.tab).toBe('general');
    goto('profiles');
    expect([app.view, app.tab]).toEqual(['system', 'modes']);
    goto('yok');
    expect(app.view).toBe('system');
  });
});

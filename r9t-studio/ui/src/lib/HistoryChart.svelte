<script module>
  // Seçilen ölçü, sayfalar arasında gezinirken korunur.
  let chosen = 'temp';
</script>

<script>
  // Son 5 dakika: SVG, yalnız yeni örnek (app.tick), boyut ya da imleç değişince hesaplanır.
  import { app, history, fmt } from './state.svelte.js';
  import Segmented from './ui/Segmented.svelte';

  const WINDOW = 300000;
  const TOP = 8;
  const C = ['var(--line)', 'var(--sand)', 'var(--t2)'];
  const MODES = {
    temp: {
      title: 'sıcaklığı', unit: '°C', tick: (v) => `${v}°`, gutter: 34, gap: 6500,
      series: [{ key: 'cpu_c', label: 'İşlemci' }, { key: 'gpu_c', label: 'Ekran kartı' }],
    },
    power: {
      title: 'gücü', unit: 'W', tick: (v) => `${fmt(v)} W`, gutter: 44, gap: 6500, digits: 1,
      series: [{ key: 'cpu_w', label: 'İşlemci' }, { key: 'gpu_w', label: 'Ekran kartı' }, { key: 'battery_w', label: 'Pil' }],
    },
    fan: {
      title: 'fan hızı', unit: 'RPM', tick: (v) => fmt(v), gutter: 42, gap: 35000,
      series: [{ key: 'cpu_rpm', label: 'İşlemci' }, { key: 'gpu_rpm', label: 'Ekran kartı' }],
    },
  };

  let mode = $state(chosen);
  let width = $state(0);
  let height = $state(0);
  let pointer = $state(null);

  const m = $derived(MODES[mode]);
  const W = $derived(width || 420);
  const H = $derived(height || 150);
  const X = $derived(W - m.gutter);

  const has = (v) => v != null && Number.isFinite(v);

  function scale(points) {
    let lo = Infinity, hi = -Infinity;
    for (const p of points) {
      for (const s of m.series) {
        const v = p[s.key];
        if (!has(v)) continue;
        if (v < lo) lo = v;
        if (v > hi) hi = v;
      }
    }
    if (mode === 'temp') {
      const a = Math.min(40, Math.floor(lo / 10) * 10), b = Math.max(95, Math.ceil(hi / 10) * 10);
      return [a, b, [50, 70, 90]];
    }
    lo = Math.min(0, lo === Infinity ? 0 : lo);
    hi = Math.max(mode === 'fan' ? 3000 : 30, hi === -Infinity ? 0 : hi);
    const raw = (hi - lo) / 3, base = 10 ** Math.floor(Math.log10(raw));
    const step = base * ([1, 2, 2.5, 5, 10].find((f) => f * base >= raw) ?? 10);
    const a = Math.floor(lo / step) * step, b = Math.ceil(hi / step) * step;
    const ticks = [];
    for (let v = a; v <= b + step / 2; v += step) ticks.push(v);
    return [a, b, ticks];
  }

  // Yumuşak eğri; denetim noktaları parçanın kutusuna kırpılır, veride olmayan tepe çizilmez.
  function curve(p) {
    if (p.length === 1) return `M${p[0].x},${p[0].y}h0.01`;
    let d = `M${p[0].x},${p[0].y}`;
    for (let i = 1; i < p.length; i++) {
      const o = p[i - 2] ?? p[i - 1], a = p[i - 1], b = p[i], n = p[i + 1] ?? b;
      const cx = (v) => Math.min(b.x, Math.max(a.x, v));
      const cy = (v) => Math.min(Math.max(a.y, b.y), Math.max(Math.min(a.y, b.y), v));
      const r = (v) => Math.round(v * 10) / 10;
      d += `C${r(cx(a.x + (b.x - o.x) / 6))},${r(cy(a.y + (b.y - o.y) / 6))} ${r(cx(b.x - (n.x - a.x) / 6))},${r(cy(b.y - (n.y - a.y) / 6))} ${r(b.x)},${r(b.y)}`;
    }
    return d;
  }

  const plot = $derived.by(() => {
    void app.tick;
    const all = history.points;
    const now = all.length ? all[all.length - 1].t : 0;
    const t0 = now - WINDOW;
    const points = all.filter((p) => p.t >= t0);
    const [lo, hi, ticks] = scale(points);
    const x = (t) => Math.round(((t - t0) / WINDOW) * X * 10) / 10;
    const y = (v) => Math.round((TOP + (H - 32) * (1 - (v - lo) / (hi - lo || 1))) * 10) / 10;
    const series = m.series.map((s, i) => {
      const segments = [];
      let lastT = null;
      for (const p of points) {
        const v = p[s.key];
        // Eksik değer 0 çizilmez; uzun boşluk çizgiyi keser.
        if (!has(v)) continue;
        if (lastT == null || p.t - lastT > m.gap) segments.push([]);
        segments[segments.length - 1].push({ x: x(p.t), y: y(v) });
        lastT = p.t;
      }
      const end = segments.at(-1)?.at(-1) ?? null;
      return { ...s, color: C[i], segments, d: segments.map(curve).join(''), end };
    });
    // Pil gücü eksiye inince dolgu sıfır çizgisinde biter.
    const base = mode === 'temp' ? H - 20 : y(0);
    const area = series[0].segments
      .filter((g) => g.length > 1)
      .map((g) => `${curve(g)}V${base}H${g[0].x}Z`)
      .join('');
    return { points, now, t0, x, y, ticks, series, area, empty: series.every((s) => !s.end) };
  });

  function ago(ms) {
    const q = Math.round(ms / 1000);
    if (q < 1) return 'şimdi';
    if (q < 60) return `${q} sn önce`;
    return `${Math.floor(q / 60)} dk ${q % 60 ? `${q % 60} sn ` : ''}önce`;
  }

  const hover = $derived.by(() => {
    if (pointer == null || plot.empty) return null;
    const t = plot.t0 + (Math.min(X, Math.max(0, pointer)) / (X || 1)) * WINDOW;
    const nearest = (list) => list.reduce((best, p) => (best == null || Math.abs(p.t - t) < Math.abs(best.t - t) ? p : best), null);
    const at = nearest(plot.points);
    const values = plot.series.map((s) => {
      const p = nearest(plot.points.filter((q) => has(q[s.key]) && Math.abs(q.t - at.t) <= m.gap));
      return { ...s, v: p ? p[s.key] : null };
    });
    const x = plot.x(at.t);
    const ys = values.filter((s) => s.v != null).map((s) => plot.y(s.v));
    const text = values.map((s, i) => `${i ? s.label.toLocaleLowerCase('tr-TR') : s.label} ${fmt(s.v, m.digits ?? 0, m.unit)}`).join(', ');
    return { x, values, top: Math.max(20, (ys.length ? Math.min(...ys) : 30) - 10), text: `${text}, ${ago(plot.now - at.t)}` };
  });

  let tipWidth = $state(0);

  function move(e) {
    pointer = e.clientX - e.currentTarget.getBoundingClientRect().left;
  }
</script>

<div class="hist">
  <div class="head">
    <h2>Son 5 dakika</h2>
    <Segmented
      label="Grafikte gösterilen"
      value={mode}
      options={[{ value: 'temp', label: 'Sıcaklık' }, { value: 'power', label: 'Güç' }, { value: 'fan', label: 'Fan' }]}
      onchange={(v) => (mode = chosen = v)}
    />
  </div>
  <div class="legend">
    {#each plot.series as s, i (s.key)}
      <span><i class:sq={i === 1} style:background={s.color}></i>{s.label}</span>
    {/each}
  </div>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="ch" bind:clientWidth={width} bind:clientHeight={height} onpointermove={move} onpointerleave={() => (pointer = null)}>
    <svg role="img" aria-label="Son 5 dakikanın işlemci ve ekran kartı {m.title}">
      {#each plot.ticks as v (v)}
        <line x1="0" x2={X} y1={plot.y(v)} y2={plot.y(v)} stroke="var(--hair)" />
        <text x={W} y={plot.y(v) + 4} text-anchor="end">{m.tick(v)}</text>
      {/each}
      {#if plot.area}<path d={plot.area} fill={C[0]} opacity=".07" />{/if}
      {#each [...plot.series].reverse() as s (s.key)}
        {#if s.end}
          <path class="ln" data-key={s.key} d={s.d} fill="none" stroke={s.color} stroke-width="2" stroke-linecap="round" />
          <circle cx={s.end.x} cy={s.end.y} r="3.5" fill={s.color} />
        {/if}
      {/each}
      <text x="0" y={H - 2}>5 dakika önce</text>
      <text x={X} y={H - 2} text-anchor="end">Şimdi</text>
      {#if plot.empty}<text x={X / 2} y={H / 2} text-anchor="middle">Henüz veri yok</text>{/if}
      {#if hover}
        <line x1={hover.x} x2={hover.x} y1="4" y2={H - 20} stroke="var(--edge)" />
        {#each hover.values as s (s.key)}
          {#if s.v != null}<circle cx={hover.x} cy={plot.y(s.v)} r="4.5" fill={s.color} stroke="var(--panel)" stroke-width="2" />{/if}
        {/each}
      {/if}
    </svg>
    {#if hover}
      <div class="tip" bind:offsetWidth={tipWidth} style:left="{Math.max(tipWidth / 2, Math.min(W - tipWidth / 2, hover.x))}px" style:top="{hover.top}px">{hover.text}</div>
    {/if}
  </div>
</div>

<style>
  .hist { display: flex; flex-direction: column; gap: 6px; min-width: 0; min-height: 0; height: 100%; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 8px 12px; flex-wrap: wrap; }
  .head h2 { font-size: 15px; line-height: 22px; font-weight: 600; margin: 0; }
  .legend { display: flex; flex-wrap: wrap; gap: 2px 18px; color: var(--t2); font-size: 13px; }
  .legend span { display: flex; align-items: center; gap: 6px; }
  .legend i { width: 9px; height: 9px; border-radius: 50%; }
  .legend i.sq { border-radius: 2px; }
  .ch { position: relative; flex: 1; min-height: 100px; min-width: 0; }
  svg { position: absolute; inset: 0; width: 100%; height: 100%; overflow: visible; }
  svg text { font-size: 12px; fill: var(--t3); font-family: inherit; }
  .tip { position: absolute; pointer-events: none; white-space: nowrap; transform: translate(-50%, -100%); z-index: 3; }
</style>

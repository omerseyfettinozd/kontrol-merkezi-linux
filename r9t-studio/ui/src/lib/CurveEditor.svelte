<script>
  // Sürüklenebilir fan eğrisi (denetimli: her değişiklik `onchange(yeniNoktalar)`).
  // Çift tık: nokta ekle. Sağ tık ya da Delete: sil. Ok tuşları: ince ayar.
  import { DUTY_FLOOR, T_MIN, T_MAX, dutyAt, validate } from './curve.js';

  let { points, interpolation = 'linear', cpuTemp = null, gpuTemp = null, disabled = false, title = '', floor = 50, onchange } = $props();

  const X0 = 30, X1 = 95;
  let width = $state(0);
  let height = $state(0);
  const W = $derived(width || 640);
  const H = $derived(height || 320);
  const L = 40, T = 12;
  const R = $derived(W - 8);
  const B = $derived(H - 26);
  const x = (t) => L + ((R - L) * (t - X0)) / (X1 - X0);
  const y = (d) => B - ((B - T) * d) / 100;
  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

  const shade = $derived(Math.max(DUTY_FLOOR, floor));
  const error = $derived(validate(points));

  const line = $derived.by(() => {
    const out = [`${x(X0)},${y(points[0][1])}`];
    // Doğrusal eğri noktaların kendisidir; yumuşak eğri tam derecelerde örneklenir
    // (ara örnekler yüzde yuvarlamasıyla basamaklı görünür).
    if (error || interpolation !== 'monotone_cubic') for (const [t, d] of points) out.push(`${x(t)},${y(d)}`);
    else {
      const [first] = points[0], [last] = points[points.length - 1];
      for (let t = first; t < last; t += 1) out.push(`${x(t)},${y(dutyAt(points, interpolation, t))}`);
      out.push(`${x(last)},${y(points[points.length - 1][1])}`);
    }
    out.push(`${x(X1)},${y(points[points.length - 1][1])}`);
    return out.join('L');
  });

  const marks = $derived(
    error
      ? []
      : [['cpu', cpuTemp], ['gpu', gpuTemp]]
          .filter(([, t]) => t != null)
          .map(([id, t]) => ({ id, x: x(clamp(t, X0, X1)), y: y(dutyAt(points, interpolation, clamp(t, X0, X1))) })),
  );

  let svg = $state();
  let drag = $state(-1);
  let focused = $state(-1);
  let pointer = null;

  const tipAt = $derived(drag >= 0 ? drag : focused);
  const tip = $derived(points[tipAt] ?? null);

  function toData(ev) {
    const r = svg.getBoundingClientRect();
    const px = ((ev.clientX - r.left) / (r.width || W)) * W;
    const py = ((ev.clientY - r.top) / (r.height || H)) * H;
    return [X0 + ((X1 - X0) * (px - L)) / (R - L), (100 * (B - py)) / (B - T)];
  }

  // Noktayı komşuları arasında tutar: sıcaklık artar, fan azalmaz.
  function put(i, t, d) {
    const prev = points[i - 1], next = points[i + 1];
    const nt = Math.round(clamp(t, prev ? prev[0] + 1 : T_MIN, next ? next[0] - 1 : T_MAX));
    const nd = Math.round(clamp(d, prev ? prev[1] : DUTY_FLOOR, next ? next[1] : 100));
    if (nt === points[i][0] && nd === points[i][1]) return;
    onchange?.(points.map((p, k) => (k === i ? [nt, nd] : [p[0], p[1]])));
  }

  function down(i, ev) {
    if (disabled || ev.button > 0) return;
    ev.preventDefault();
    ev.currentTarget.focus?.();
    drag = i;
    pointer = ev.pointerId;
    svg.setPointerCapture?.(ev.pointerId);
  }

  function move(ev) {
    if (drag < 0 || disabled) return;
    // Düğme pencere dışında bırakıldıysa sürükleme sürmesin.
    if (ev.buttons === 0) return release();
    put(drag, ...toData(ev));
  }

  function release() {
    if (drag < 0) return;
    drag = -1;
    if (pointer != null && svg?.hasPointerCapture?.(pointer)) svg.releasePointerCapture(pointer);
    pointer = null;
  }

  function add(ev) {
    if (disabled || points.length >= 10) return;
    let [t, d] = toData(ev);
    t = Math.round(t);
    if (t < T_MIN || t > T_MAX || points.some((p) => p[0] === t)) return;
    const i = points.findIndex((p) => p[0] > t);
    const at = i < 0 ? points.length : i;
    d = Math.round(clamp(d, points[at - 1]?.[1] ?? DUTY_FLOOR, points[at]?.[1] ?? 100));
    const next = points.map((p) => [p[0], p[1]]);
    next.splice(at, 0, [t, d]);
    onchange?.(next);
  }

  function remove(i) {
    if (disabled || points.length <= 2) return;
    release();
    onchange?.(points.filter((_, k) => k !== i).map((p) => [p[0], p[1]]));
  }

  function key(i, ev) {
    if (disabled) return;
    if (ev.key === 'Delete') {
      ev.preventDefault();
      return remove(i);
    }
    const step = { ArrowUp: [0, 1], ArrowDown: [0, -1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] }[ev.key];
    if (!step) return;
    ev.preventDefault();
    put(i, points[i][0] + step[0], points[i][1] + step[1]);
  }
</script>

<svelte:window onblur={release} />

<div class="cv" class:off={disabled} title={title || undefined} bind:clientWidth={width} bind:clientHeight={height}>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <svg
    bind:this={svg}
    viewBox="0 0 {W} {H}"
    role="group"
    aria-label="Fan eğrisi"
    onpointermove={move}
    onpointerup={release}
    onpointercancel={release}
    onlostpointercapture={release}
    ondblclick={add}>
    <rect class="floor" x={L} y={y(shade)} width={Math.max(0, R - L)} height={Math.max(0, y(0) - y(shade))} />
    {#each [0, 25, 50, 75, 100] as d (d)}
      <line class="grid" x1={L} x2={R} y1={y(d)} y2={y(d)} />
      <text x={L - 8} y={y(d) + 4} text-anchor="end">%{d}</text>
    {/each}
    {#each [30, 45, 60, 75, 90] as t (t)}
      <text x={x(t)} y={H - 6} text-anchor={t === 30 ? 'start' : 'middle'}>{t} °C</text>
    {/each}
    <text x={R - 8} y={y(0) - 8} text-anchor="end">Fan tabanı %{shade}</text>
    <path class="area" d="M{line}L{x(X1)},{B}L{x(X0)},{B}Z" />
    <path class="curve" class:invalid={!!error} d="M{line}" />
    {#each marks as m (m.id)}
      <line class="mark {m.id}" x1={m.x} x2={m.x} y1={m.y} y2={B} />
      {#if m.id === 'cpu'}
        <circle class="dot cpu" data-mark="cpu" cx={m.x} cy={m.y} r="5" />
      {:else}
        <rect class="dot gpu" data-mark="gpu" x={m.x - 4.5} y={m.y - 4.5} width="9" height="9" rx="2" />
      {/if}
    {/each}
    {#each points as [t, d], i (i)}
      <g
        class="pt"
        role="slider"
        tabindex={disabled ? -1 : 0}
        aria-label="{i + 1}. nokta"
        aria-disabled={disabled}
        aria-valuemin={DUTY_FLOOR}
        aria-valuemax="100"
        aria-valuenow={d}
        aria-valuetext="{t} °C, fan %{d}"
        transform="translate({x(t)},{y(d)})"
        onpointerdown={(e) => down(i, e)}
        oncontextmenu={(e) => {
          e.preventDefault();
          remove(i);
        }}
        onkeydown={(e) => key(i, e)}
        onfocus={() => (focused = i)}
        onblur={() => {
          focused = -1;
          release();
        }}>
        <circle r="18" fill="transparent" />
        <circle class="r" r="7.5" />
      </g>
    {/each}
  </svg>
  {#if tip && !disabled}
    <div class="tip" style:left="{clamp(x(tip[0]), 70, W - 70)}px" style:top="{y(tip[1]) < 44 ? y(tip[1]) + 46 : y(tip[1]) - 16}px">{tip[0]} °C'de fan %{tip[1]}</div>
  {/if}
</div>
{#if error}<p class="err" role="alert">{error}</p>{/if}

<style>
  .cv { position: relative; height: clamp(270px, calc(100vh - 468px), 520px); margin-top: 16px; }
  svg { position: absolute; inset: 0; width: 100%; height: 100%; touch-action: none; overflow: visible; -webkit-user-select: none; user-select: none; }
  text { font-size: 12px; fill: var(--t3); }
  .floor { fill: var(--wash); }
  .grid { stroke: var(--hair); }
  .area { fill: var(--line); opacity: 0.09; }
  .curve { fill: none; stroke: var(--line); stroke-width: 2.5; stroke-linejoin: round; stroke-linecap: round; }
  .curve.invalid { stroke: var(--hot); stroke-dasharray: 6 4; }
  .mark { stroke-width: 1.5; opacity: 0.55; }
  .mark.cpu { stroke: var(--line); }
  .mark.gpu { stroke: var(--sand); }
  .dot.cpu { fill: var(--line); }
  .dot.gpu { fill: var(--sand); }
  .pt { cursor: grab; outline: none; }
  .pt:active { cursor: grabbing; }
  .r { fill: var(--panel); stroke: var(--line); stroke-width: 2.5; }
  .pt:hover .r { fill: var(--line); }
  .pt:focus-visible .r { stroke: var(--white); stroke-width: 3; }
  .off { opacity: 0.55; }
  .off .pt { cursor: not-allowed; }
  .err { color: var(--hot); font-size: 13px; margin-top: 8px; }
</style>

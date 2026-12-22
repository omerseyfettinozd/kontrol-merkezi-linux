<script>
  // Ekrandaki klavye. `colorOf(id)` tuşun ışığını verir (null = sönük). Boyama
  // kipinde sürükleme boyar; `onchoose` verilirse tuşlar yalnız seçilir.
  import { KEYS, KW, KH, KX, KY, ICONS, neighbor } from './layout.js';
  import { painter } from './painter.js';

  let {
    colorOf = () => null,
    brightness = 100,
    disabled = false,
    reason = '',
    unmapped = null,
    marked = null,
    anim = null,
    onpaint,
    onpick,
    onchoose,
  } = $props();

  let focusId = $state('esc');
  const GAP = 0.045;
  const pc = (v, m) => `${(v / m) * 100}%`;

  const look = (id) => {
    const c = colorOf(id);
    return c && c !== '#000000' && brightness > 0 ? `color-mix(in srgb, ${c} ${Math.round(25 + (brightness / 100) * 75)}%, #1a1516)` : null;
  };
  const delay = (k) => (anim?.kind === 'wave' ? `${(((k.x + k.w / 2) / KW - 1) * anim.seconds).toFixed(2)}s` : null);

  function click(e, id) {
    focusId = id;
    if (onchoose) onchoose(id, e);
    // İşaretçi tıkı `painter`'da işlendi; burası yalnız Boşluk/Enter.
    else if (e.detail === 0) onpaint?.(id);
  }
  function keys(e) {
    const from = e.target.dataset?.id;
    if (!from || !e.key.startsWith('Arrow')) return;
    e.preventDefault();
    const next = neighbor(from, e.key);
    focusId = next;
    e.currentTarget.querySelector(`[data-id="${next}"]`)?.focus();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="kb"
  class:breathe={anim?.kind === 'breathing'}
  class:wave={anim?.kind === 'wave'}
  style:--sp={anim ? `${anim.seconds}s` : null}
  role="group"
  aria-label="Klavye"
  onkeydown={keys}
  use:painter={{ enabled: !disabled && !onchoose, paint: (id) => onpaint?.(id), pick: (id) => onpick?.(id) }}
>
  {#each KEYS as k (k.id)}
    {@const color = look(k.id)}
    {@const free = unmapped?.(k.id)}
    <button
      type="button"
      class="k {k.kind}"
      class:off={!color}
      class:done={marked?.has(k.id)}
      class:free
      data-id={k.id}
      data-paint={free ? undefined : k.id}
      style:left={pc(k.x + KX + GAP, KW)}
      style:top={pc(k.y + KY + GAP, KH)}
      style:width={pc(k.w - 2 * GAP, KW)}
      style:height={pc(k.h - 2 * GAP, KH)}
      style:--k={color}
      style:animation-delay={delay(k)}
      tabindex={focusId === k.id ? 0 : -1}
      aria-label={marked?.has(k.id) ? `${k.name}, eşleşti` : free ? `${k.name}, ışığı eşleştirilmedi` : k.name}
      title={(disabled && reason) || undefined}
      {disabled}
      onfocus={() => (focusId = k.id)}
      onclick={(e) => click(e, k.id)}
    >
      {#if k.icon}
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d={ICONS[k.icon]} /></svg>
      {:else if k.top}
        <i aria-hidden="true">{k.top}</i><i class="b" aria-hidden="true">{k.text}</i>{#if k.alt}<i class="g" aria-hidden="true">{k.alt}</i>{/if}
      {:else}
        <i aria-hidden="true">{k.text}</i>
      {/if}
    </button>
  {/each}
</div>

<style>
  .kb { position: relative; aspect-ratio: 19.35 / 7.2; width: 100%; max-width: max(760px, calc((100vh - 452px) * 2.69)); margin: 14px auto; container-type: inline-size; touch-action: none; user-select: none; }
  .kb::before { content: ''; position: absolute; inset: 0; background: var(--in); border-radius: 12px; clip-path: polygon(0 0, 100% 0, 100% 95.5%, 98.2% 100%, 62% 100%, 58.6% 86.5%, 0 86.5%); }
  .k {
    position: absolute; border-radius: 0.42cqw; background: var(--k, #352e2f);
    box-shadow: 0 0 0.7cqw color-mix(in srgb, var(--k, transparent) 45%, transparent);
    color: color-mix(in srgb, var(--k, #6d6263) 55%, #fff);
    font-size: max(9px, 1.22cqw); font-weight: 500; line-height: 1.15;
  }
  .k::before {
    content: ''; position: absolute; inset: max(1.5px, 0.17cqw); border-radius: 0.3cqw;
    background: linear-gradient(color-mix(in srgb, var(--k, #1c1718) 9%, #1b1819), color-mix(in srgb, var(--k, #151112) 5%, #141213));
  }
  .k.off { color: var(--t3); }
  .k:hover:not(:disabled) { filter: brightness(1.3); }
  .k:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; z-index: 2; }
  .k.free { opacity: 0.45; }
  .k.done { background: var(--sand); }
  .k.done::before { background: color-mix(in srgb, var(--red) 30%, var(--panel)); }
  .k.done.off { color: var(--t1); }
  i { position: absolute; font-style: normal; pointer-events: none; white-space: nowrap; left: 18%; top: 12%; }
  .f i, .m i { left: 0; right: 0; text-align: center; top: 50%; transform: translateY(-50%); }
  .f i { font-size: max(8px, 0.86cqw); }
  .m i { font-size: max(8.5px, 1.02cqw); }
  i.b { top: auto; bottom: 10%; }
  i.g { top: auto; bottom: 10%; left: auto; right: 14%; font-size: max(8px, 0.86cqw); opacity: 0.8; }
  .n i.b { font-size: max(7.5px, 0.8cqw); opacity: 0.85; }
  svg { position: absolute; inset: 0; margin: auto; width: max(10px, 1.5cqw); height: max(10px, 1.5cqw); fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; pointer-events: none; }
  .iso, .iso::before { clip-path: polygon(0 0, 100% 0, 100% 100%, 16.7% 100%, 16.7% 50%, 0 50%); }
  .iso::before { clip-path: polygon(0 0, 100% 0, 100% 100%, 17.2% 100%, 17.2% calc(50% - max(1.5px, 0.17cqw)), 0 calc(50% - max(1.5px, 0.17cqw))); }
  .breathe .k { animation: breathe var(--sp) ease-in-out infinite; }
  .wave .k { animation: wave var(--sp) ease-in-out infinite; }
  @keyframes breathe { 0%, 100% { filter: brightness(0.15); } 50% { filter: brightness(1); } }
  @keyframes wave { 50% { filter: brightness(0.25); } }
</style>

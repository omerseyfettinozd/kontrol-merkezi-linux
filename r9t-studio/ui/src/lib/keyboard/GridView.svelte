<script>
  // Ham 126 kanal (6×21), eski görünümdeki ızgara ve satır/sütun grupları.
  import { ROWS, COLS, CHANNELS, KEY_BY_ID, toRgb } from './layout.js';
  import { painter } from './painter.js';

  let { colors, map, disabled = false, reason = '', onpaint, onpick } = $props();

  let focus = $state(0);
  const name = (i) => (map.verified ? KEY_BY_ID.get(map.idOf[i]) : null);
  const fill = (pred) => {
    const list = [];
    for (let i = 0; i < CHANNELS; i++) if (pred(Math.floor(i / COLS), i % COLS)) list.push(i);
    onpaint(list);
  };
  const GROUPS = [
    { name: 'Tümü', f: () => true },
    ...Array.from({ length: ROWS }, (_, r) => ({ name: `Satır ${r + 1}`, f: (row) => row === r })),
    { name: 'Sütun 1–8', f: (_, c) => c < 8 },
    { name: 'Sütun 9–16', f: (_, c) => c >= 8 && c < 16 },
    { name: 'Sütun 17–21', f: (_, c) => c >= 16 },
  ];
  function keys(e) {
    const d = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -COLS, ArrowDown: COLS }[e.key];
    if (!d) return;
    e.preventDefault();
    const next = focus + d;
    if (next < 0 || next >= CHANNELS) return;
    focus = next;
    e.currentTarget.children[next].focus();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="grid" role="group" aria-label="Klavye LED ızgarası" onkeydown={keys} use:painter={{ enabled: !disabled, paint: (i) => onpaint([Number(i)]), pick: (i) => onpick(Number(i)) }}>
  {#each colors as c, i (i)}
    {@const k = name(i)}
    <button
      type="button"
      class="cell"
      style:background={c}
      style:color={toRgb(c).reduce((a, b) => a + b, 0) > 380 ? 'var(--ink)' : 'var(--t1)'}
      data-paint={i}
      tabindex={focus === i ? 0 : -1}
      aria-label="LED {i} (satır {Math.floor(i / COLS) + 1}, sütun {(i % COLS) + 1}){k ? ` ${k.name}` : ''}"
      title={(disabled && reason) || undefined}
      {disabled}
      onfocus={() => (focus = i)}
      onclick={(e) => e.detail === 0 && onpaint([i])}>{k?.text ?? ''}</button>
  {/each}
</div>
<div class="quick">
  {#each GROUPS as g (g.name)}
    <button type="button" class="btn s" {disabled} title={reason || undefined} onclick={() => fill(g.f)}>{g.name}</button>
  {/each}
</div>

<style>
  .grid { display: grid; grid-template-columns: repeat(21, minmax(0, 1fr)); gap: 4px; margin: 14px 0 10px; user-select: none; touch-action: none; }
  .cell { aspect-ratio: 1.15; min-width: 0; overflow: hidden; border-radius: 5px; font-size: 9px; font-weight: 600; box-shadow: inset 0 0 0 1px var(--edge); }
  .cell:hover:not(:disabled) { box-shadow: inset 0 0 0 1px var(--t1); }
  .quick { display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 14px; }
</style>

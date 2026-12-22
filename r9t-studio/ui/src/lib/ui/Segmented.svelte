<script>
  // radiogroup + ok tuşları. Seçim `value`'dan gelir; tıklama yalnız `onchange` çağırır.
  let { options = [], value = null, label, disabled = false, wide = false, onchange } = $props();

  const off = (o) => disabled || !!o.disabled;
  // Tek sekme durağı: seçili seçenek, yoksa ilk etkin seçenek.
  const stop = $derived.by(() => {
    const i = options.findIndex((o) => o.value === value && !off(o));
    return i >= 0 ? i : options.findIndex((o) => !off(o));
  });

  function key(e) {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const buttons = [...e.currentTarget.children];
    const from = buttons.indexOf(document.activeElement);
    if (from < 0) return;
    for (let n = 1; n < options.length; n++) {
      const i = (((from + step * n) % options.length) + options.length) % options.length;
      if (!off(options[i])) {
        buttons[i].focus();
        onchange?.(options[i].value);
        return;
      }
    }
  }
</script>

<!-- svelte-ignore a11y_interactive_supports_focus -->
<div class="seg" class:w={wide} role="radiogroup" aria-label={label} onkeydown={key}>
  {#each options as o, i (o.value)}
    <button
      type="button"
      role="radio"
      aria-checked={o.value === value ? 'true' : 'false'}
      tabindex={i === stop ? 0 : -1}
      disabled={off(o)}
      title={o.title || undefined}
      onclick={() => onchange?.(o.value)}>{o.label}</button>
  {/each}
</div>

<script>
  // Dolgulu iz, sağda biçimlenmiş değer. `onchange` yalnız bırakınca çağrılır.
  let { value = $bindable(), min = 0, max = 100, step = 1, label, disabled = false, format, oninput, onchange } = $props();

  const num = $derived(typeof value === 'number' && Number.isFinite(value) ? value : null);
  const fill = $derived(num == null || max <= min ? 0 : Math.min(100, Math.max(0, ((num - min) / (max - min)) * 100)));
  const text = $derived(format ? format(num) : (num ?? '—'));
</script>

<div class="slider">
  <input
    type="range"
    {min}
    {max}
    {step}
    value={num ?? min}
    {disabled}
    aria-label={label}
    aria-valuetext={String(text)}
    style:--f="{fill}%"
    oninput={(e) => {
      value = Number(e.currentTarget.value);
      oninput?.(value);
    }}
    onchange={(e) => onchange?.(Number(e.currentTarget.value))} />
  <b>{text}</b>
</div>

<style>
  .slider { display: flex; align-items: center; gap: 12px; min-width: 0; }
  input { flex: 1 1 150px; min-width: 80px; }
  b { font-weight: 500; min-width: 44px; text-align: right; white-space: nowrap; }
  b:empty { display: none; }
</style>

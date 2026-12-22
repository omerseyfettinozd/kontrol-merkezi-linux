<script>
  // Denetimli anahtar: görünüm yalnız `checked`'den gelir.
  let { checked = false, label, disabled = false, title = '', onchange } = $props();
</script>

<button
  type="button"
  class="sw"
  role="switch"
  aria-checked={checked ? 'true' : 'false'}
  aria-label={label}
  title={title || undefined}
  {disabled}
  onclick={() => onchange?.(!checked)}></button>

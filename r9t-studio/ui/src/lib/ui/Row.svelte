<script>
  let { label, hint = '', big = false, children } = $props();
</script>

<div class="li" class:big={big || !!hint}>
  <span class={hint || big ? undefined : 't2'}>{label}{#if hint}<small>{hint}</small>{/if}</span>
  <div class="c">{@render children?.()}</div>
</div>

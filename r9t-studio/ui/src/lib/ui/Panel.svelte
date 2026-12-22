<script>
  let { title = '', children, actions } = $props();
</script>

<section class="pn">
  {#if title || actions}
    <div class="bar">
      {#if title}<h2>{title}</h2>{/if}
      {@render actions?.()}
    </div>
  {/if}
  {@render children?.()}
</section>

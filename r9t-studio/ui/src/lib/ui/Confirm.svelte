<script>
  // İki adımlı onay: ilk tık yalnız sorar.
  import { tick } from 'svelte';

  let { label, confirmLabel, disabled = false, title = '', onconfirm } = $props();

  let asking = $state(false);
  let first = $state(null);
  let cancel = $state(null);
  const open = $derived(asking && !disabled);
  $effect(() => {
    if (disabled) asking = false;
  });

  async function ask() {
    asking = true;
    await tick();
    // Odak "Vazgeç"te: art arda Enter yanlışlıkla onaylamaz.
    cancel?.focus();
  }
  async function close() {
    asking = false;
    await tick();
    first?.focus();
  }
  function confirm(e) {
    // Çift tıklamanın ikinci tıkı onay sayılmaz.
    if (e.detail > 1) return;
    close();
    onconfirm?.();
  }
  function key(e) {
    if (e.key === 'Escape') close();
  }
</script>

{#if open}
  <span class="confirm" role="group" aria-label={label}>
    <button type="button" class="btn s d" onclick={confirm} onkeydown={key}>{confirmLabel}</button>
    <button type="button" class="btn s g" bind:this={cancel} onclick={close} onkeydown={key}>Vazgeç</button>
  </span>
{:else}
  <button type="button" class="btn s" bind:this={first} {disabled} title={(disabled && title) || undefined} onclick={ask}>{label}</button>
{/if}

<style>
  .confirm { display: inline-flex; gap: 8px; }
</style>

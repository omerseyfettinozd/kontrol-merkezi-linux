<script>
  // Ejderha şeritli sayfa başlığı; şerit göz görünümünü izler. Biçim app.css `.ph`.
  import { prefs } from '../prefs.svelte.js';
  import gercek from '../../assets/serit-gercek.webp';
  import cizgi from '../../assets/serit-cizgi.webp';
  import gravur from '../../assets/serit-gravur.webp';

  let { title, sub = '' } = $props();
  const strips = [gercek, cizgi, gravur];
</script>

<header class="ph" style:--deri={`url("${strips[prefs.look] ?? gravur}")`}>
  <div>
    <h1>{title}</h1>
    {#if sub}<p>{sub}</p>{/if}
  </div>
</header>

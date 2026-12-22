<script>
  import { onMount } from 'svelte';
  import { app, start, val, fmt, isShadow, canControl, control, refreshSession, goto } from './lib/state.svelte.js';
  import Home from './lib/pages/Home.svelte';
  import Cooling from './lib/pages/Cooling.svelte';
  import Keyboard from './lib/pages/Keyboard.svelte';
  import Display from './lib/pages/Display.svelte';
  import System from './lib/pages/System.svelte';
  import logo from './assets/logo-kucuk.png';

  // Simgeler sabit çizimdir (prototipten), dışarıdan veri almaz.
  const PAGES = [
    { id: 'home', name: 'Ana ekran', comp: Home, icon: '<path d="M3 8.2 9 3l6 5.2V15H3z"/><path d="M7.2 15v-4h3.6v4"/>' },
    { id: 'cooling', name: 'Soğutma', comp: Cooling, icon: '<circle cx="9" cy="9" r="1.6"/><path d="M9 7.4C8 4.5 9 2.5 11 2.5c2 0 2.2 3 .4 4.9M10.6 9c2.9-1 4.9 0 4.9 2 0 2-3 2.2-4.9.4M9 10.6c1 2.9 0 4.9-2 4.9-2 0-2.2-3-.4-4.9M7.4 9c-2.9 1-4.9 0-4.9-2 0-2 3-2.2 4.9-.4"/>' },
    { id: 'keyboard', name: 'Klavye', comp: Keyboard, icon: '<rect x="2" y="4.5" width="14" height="9" rx="2"/><path d="M5 7.5h.01M8 7.5h.01M11 7.5h.01M13.5 7.5h.01M6 10.7h6"/>' },
    { id: 'display', name: 'Ekran', comp: Display, icon: '<rect x="2" y="3" width="14" height="9.5" rx="1.8"/><path d="M6.5 15.5h5"/>' },
    { id: 'system', name: 'Sistem', comp: System, icon: '<rect x="4.5" y="4.5" width="9" height="9" rx="1.8"/><path d="M7 2v2.5M11 2v2.5M7 13.5V16M11 13.5V16M2 7h2.5M2 11h2.5M13.5 7H16M13.5 11H16"/>' },
  ];

  const current = $derived(PAGES.find((p) => p.id === app.view) ?? PAGES[0]);
  const s = $derived(app.snap);
  const vramPct = $derived.by(() => {
    const u = val(s?.gpu?.vram_used_mib), t = val(s?.gpu?.vram_total_mib);
    return u != null && t ? (u / t) * 100 : null;
  });
  // Düğme yalnız kullanıcının istediği tam hızda basılı görünür. Fanları koruma
  // (sıcaklık, sistem ya da fan durması) tam hıza aldıysa basmak kullanıcının eğrisini
  // silerdi. İstenen kipi canlı olarak yalnız authority.reason bildirir.
  const requested = $derived(s?.authority?.reason === 'maksimum fan');
  const guarded = $derived(!!s?.authority?.guard_active || val(s?.fans?.thermal_override) === true || (val(s?.fans?.mode) === 'boost' && !requested));
  const boostOn = $derived(requested && !guarded);
  const boostWhy = $derived(!canControl() ? 'r9td denetimde değil' : guarded ? 'Koruma fanları tam hızda tutuyor. Koruma bitince kullanılabilir.' : undefined);
  const powerLine = $derived.by(() => {
    const ac = val(s?.power?.ac_online), pct = val(s?.power?.battery?.percent);
    const source = ac == null ? 'Güç' : ac ? 'Prizde' : 'Pilde';
    return `${source}, pil ${pct == null ? '—' : '%' + fmt(pct)}`;
  });

  // Bağlantı satırı yalnız bir şey eksikken görünür; ayrıntı `title`'da.
  const problems = $derived(
    [
      !app.connected ? 'r9td bağlı değil' : isShadow() ? 'r9td salt okunur' : null,
      !app.session ? 'r9t-session yok' : null,
    ].filter(Boolean),
  );
  const detail = $derived(
    [
      app.hello ? `r9td ${app.hello.version}, protokol ${app.hello.protocol_version}` : null,
      !app.connected ? (app.daemonError ?? 'r9td yanıtı bekleniyor') : isShadow() ? 'r9td gölge modunda: veriler canlı, denetim kapalı' : 'r9td denetimde',
      app.session ? 'r9t-session çalışıyor' : (app.sessionError ?? 'r9t-session çalışmıyor'),
    ]
      .filter(Boolean)
      .join('\n'),
  );

  // Dar pencerede menüde yalnız simge kalır; ipucu ancak o zaman gerekir.
  let innerWidth = $state(1200);
  const narrow = $derived(innerWidth <= 860);

  let main = $state(null);
  $effect(() => {
    current.id;
    if (main) main.scrollTop = 0;
  });

  onMount(() => {
    start();
    const id = setInterval(() => {
      if (!document.hidden) refreshSession();
    }, 5000);
    return () => clearInterval(id);
  });
</script>

<svelte:window bind:innerWidth />

<div class="shell">
  <aside>
    <div class="brand" title={detail}>
      <img src={logo} width="26" height="26" alt="" />
      <span>R9T Studio</span>
    </div>
    <nav aria-label="Sayfalar">
      {#each PAGES as p (p.id)}
        <button type="button" title={narrow ? p.name : undefined} aria-label={p.name} aria-current={current.id === p.id ? 'page' : undefined} onclick={() => goto(p.id)}>
          <svg viewBox="0 0 18 18" aria-hidden="true">{@html p.icon}</svg>
          <span>{p.name}</span>
        </button>
      {/each}
    </nav>
    <div class="foot">
      {#if problems.length}
        <p class="status" title={detail}><i aria-hidden="true"></i><span>{problems.join(', ')}</span></p>
      {/if}
      <p class="power">{powerLine}</p>
      <button
        type="button"
        class="btn maxfan"
        aria-pressed={boostOn}
        aria-label={boostOn ? 'Tam hızı kapat' : 'Fanları tam hıza al'}
        disabled={!!boostWhy}
        title={boostWhy}
        onclick={() => (boostOn ? control('auto') : control('fan_boost'))}>
        <svg viewBox="0 0 18 18" aria-hidden="true">{@html PAGES[1].icon}</svg>
        <span>{boostOn ? 'Tam hızı kapat' : 'Fanları tam hıza al'}</span>
      </button>
    </div>
  </aside>

  <div class="col">
    {#if !app.connected}
      <div class="banner bad" role="alert">
        <span>r9td’ye bağlanılamıyor: {app.daemonError ?? 'bekleniyor…'}. 2 saniyede bir yeniden denenir.</span>
      </div>
    {:else}
      {#if s?.authority?.guard_active}
        <div class="banner bad" role="alert">
          <span><b>Termal koruma etkin.</b> Fanlar tam hızda (işlemci 90 °C ya da ekran kartı 84 °C üstü). Sıcaklık düşünce bırakılır.</span>
        </div>
      {/if}
      {#if isShadow()}
        <div class="banner" role="status" title="Denetim için r9td etkin olmalı (r9tctl switch).">
          <span>r9td salt okunur gölge modunda: veriler canlıdır, ayar değiştiren düğmeler kapalıdır.</span>
        </div>
      {/if}
    {/if}
    {#if vramPct != null && vramPct >= 90}
      <!-- Ekran dGPU'ya bağlı: VRAM dolunca yeni pencereler boş/siyah açılır (nvidia-drm GEM ayıramaz). -->
      <div class="banner warn">
        <span>dGPU belleği %{fmt(vramPct)} dolu ({fmt(val(s.gpu.vram_used_mib) / 1024, 1)} / {fmt(val(s.gpu.vram_total_mib) / 1024, 1)} GB). Yeni pencereler boş açılabilir.</span>
        {#if current.id !== 'display'}<button type="button" class="btn s" onclick={() => goto('display')}>Belleği tutan süreçler</button>{/if}
      </div>
    {/if}

    <main id="main" bind:this={main}>
      {#key current.id}
        <current.comp />
      {/key}
    </main>
  </div>

  <div class="toasts" aria-live="polite">
    {#each app.toasts as t (t.id)}
      <div class="toast {t.kind}" role={t.kind === 'bad' ? 'alert' : undefined}>{t.text}</div>
    {/each}
  </div>
</div>

<style>
  .shell { display: grid; grid-template-columns: 212px minmax(0, 1fr); grid-template-rows: minmax(0, 1fr); height: 100vh; }
  aside { padding: 20px 12px 16px; display: flex; flex-direction: column; border-right: 1px solid var(--hair); min-height: 0; overflow-y: auto; }
  .brand { display: flex; align-items: center; gap: 10px; font-weight: 600; padding: 0 9px 18px; }
  .brand img { flex: none; }
  nav { display: grid; gap: 2px; }
  nav button { display: flex; align-items: center; gap: 12px; height: 40px; padding: 0 10px; border-radius: 8px; color: var(--t2); font-weight: 500; text-align: left; }
  nav button:hover { background: var(--panel); color: var(--t1); }
  nav button[aria-current] { background: var(--up); color: var(--t1); }
  svg { width: 18px; height: 18px; flex: none; fill: none; stroke: currentColor; stroke-width: 1.5; stroke-linecap: round; stroke-linejoin: round; }
  .foot { margin-top: auto; padding-top: 16px; display: grid; gap: 12px; }
  .foot p { padding: 0 10px; color: var(--t2); }
  .status { display: flex; align-items: baseline; gap: 8px; font-size: 13px; }
  .status i { width: 8px; height: 8px; border-radius: 50%; background: var(--hot); flex: none; }
  .maxfan svg { display: none; }

  .col { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  main { flex: 1; min-height: 0; overflow: auto; scrollbar-gutter: stable both-edges; scrollbar-color: var(--scroll) transparent; }

  .banner {
    display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap;
    margin: 12px 24px 0; padding: 10px 16px; border-radius: 10px; background: var(--panel); box-shadow: inset 0 0 0 1px var(--edge);
  }
  .banner.warn { box-shadow: inset 0 0 0 1px var(--sand); }
  .banner.bad { background: var(--float); box-shadow: inset 0 0 0 1px var(--line); color: var(--t1); }
  .banner.bad b { color: var(--hot); }
  .banner span { min-width: 0; overflow-wrap: anywhere; }

  .toasts {
    position: fixed; left: calc(50% + 106px); bottom: 24px; transform: translateX(-50%); z-index: 9;
    display: flex; flex-direction: column; align-items: center; gap: 8px; width: max-content; max-width: min(480px, calc(100vw - 260px));
  }
  .toast { background: var(--float); padding: 10px 16px; border-radius: 10px; box-shadow: 0 0 0 1px var(--edge), 0 12px 32px -8px var(--shadow); overflow-wrap: anywhere; animation: in 0.18s var(--out); }
  .toast.warn { box-shadow: 0 0 0 1px var(--sand), 0 12px 32px -8px var(--shadow); }
  .toast.bad { box-shadow: 0 0 0 1px var(--line), 0 12px 32px -8px var(--shadow); color: var(--danger-text); }
  @keyframes in { from { opacity: 0; transform: translateY(6px); } }

  @media (max-width: 860px) {
    .shell { grid-template-columns: 60px minmax(0, 1fr); }
    aside { padding-left: 8px; padding-right: 8px; }
    .brand { justify-content: center; padding-left: 0; padding-right: 0; }
    .brand span, nav button span, .power, .maxfan span, .status span { display: none; }
    nav button { justify-content: center; padding: 0; }
    .foot p { padding: 0; }
    .status { justify-content: center; }
    .maxfan { padding: 0; display: grid; place-items: center; }
    .maxfan svg { display: block; }
    .toasts { left: 50%; max-width: calc(100vw - 80px); }
  }
</style>

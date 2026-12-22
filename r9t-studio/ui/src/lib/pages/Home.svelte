<script>
  import { untrack } from 'svelte';
  import { app, val, fmt, isFresh, cap, canControl, control } from '../state.svelte.js';
  import { prefs } from '../prefs.svelte.js';
  import { modes, activeKey, mhz } from '../modes.js';
  import { copyOf } from '../system/common.js';
  import Eye from '../Eye.svelte';
  import HistoryChart from '../HistoryChart.svelte';
  import Switch from '../ui/Switch.svelte';

  const s = $derived(app.snap);
  const ctl = $derived(canControl());
  const ctlReason = 'r9td denetimde değil (gölge modu ya da bağlantı yok)';
  const onBattery = $derived(val(s?.power?.ac_online) === false);

  const list = $derived(modes(app.caps) ?? []);
  const groups = $derived(
    [['daily', 'Her gün'], ['game', 'Oyun']].map(([id, title]) => ({ id, title, items: list.filter((x) => x.group === id) })).filter((g) => g.items.length),
  );
  // Seçim yalnız sunucunun bildirdiği etkin profilden gelir.
  // Otomasyon hazır modu politikadaki kopyasının adıyla bildirir.
  const active = $derived.by(() => {
    if (!s) return null;
    const name = s.authority?.active_profile, saved = app.policy?.document?.profiles?.[name];
    return activeKey(s) ?? (saved ? copyOf(name, saved)?.key : null) ?? null;
  });
  const activeMode = $derived(list.find((x) => x.key === active) ?? null);
  const activeName = $derived(activeMode?.name ?? '');
  const userProfile = $derived(!active && s?.authority?.active_profile ? s.authority.active_profile : null);

  const blocked = (key) => (!ctl ? ctlReason : key === 'turbo' && onBattery ? 'Turbo yalnız prizde çalışır' : '');

  let blinkKey = $state(0);
  let pendingKey = $state(null);
  let focusKey = $state(null);
  let clicked = null;
  let previous = null;
  let seen = false;

  // Etkin mod gerçekten değişince bir kırpma; tıklamayla kırpılan değişim ikinci kez kırpmaz.
  $effect(() => {
    const next = active, live = !!s;
    untrack(() => {
      if (live && seen && next !== previous) {
        if (next !== clicked) blinkKey++;
        clicked = null;
      }
      previous = next;
      seen = live;
    });
  });

  const tabKey = $derived.by(() => {
    const open = list.filter((x) => !blocked(x.key));
    return [focusKey, active].find((k) => open.some((x) => x.key === k)) ?? open[0]?.key ?? null;
  });

  async function apply(key) {
    if (app.pending.preset) return;
    blinkKey++;
    clicked = key === active ? null : key;
    pendingKey = key;
    const r = await control('thermal_preset', { preset: key }, { key: 'preset' });
    if (!r) clicked = null;
    pendingKey = null;
  }

  // Ok tuşları yalnız odağı taşır: mod uygulamak donanımı değiştirir (Enter, Boşluk ya da tık).
  function arrows(e) {
    const d = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
    if (!d) return;
    e.preventDefault();
    const items = [...e.currentTarget.querySelectorAll('[role="radio"]:not(:disabled)')];
    if (!items.length) return;
    const i = items.indexOf(document.activeElement);
    items[(i + d + items.length) % items.length].focus();
  }

  const stale = (f, ms = 10000) => val(f) != null && !isFresh(f, ms);
  const num = (f, unit, digits = 0) => fmt(val(f), digits, unit);
  const gb = (mib) => fmt(mib / 1024, mib % 1024 ? 1 : 0);

  const vram = $derived.by(() => {
    const u = val(s?.gpu?.vram_used_mib), t = val(s?.gpu?.vram_total_mib);
    return u != null && t != null ? `${fmt(u / 1024, 1)} / ${gb(t)} GB` : '—';
  });

  const panels = $derived([
    {
      id: 'cpu',
      title: 'İşlemci',
      temp: s?.cpu?.ec_temp_c,
      rows: [
        ['Güç', num(s?.cpu?.package_w, 'W'), stale(s?.cpu?.package_w)],
        ['Hız', num(s?.cpu?.freq_mhz, 'MHz'), stale(s?.cpu?.freq_mhz)],
        ['En yüksek', mhz(val(s?.cpu?.max_freq_mhz)), stale(s?.cpu?.max_freq_mhz)],
        ['Fan', num(s?.fans?.cpu_rpm, 'RPM'), stale(s?.fans?.cpu_rpm, 40000)],
      ],
    },
    {
      id: 'gpu',
      title: 'Ekran kartı',
      temp: s?.gpu?.ec_temp_c,
      rows: [
        ['Güç', num(s?.gpu?.power_w, 'W'), stale(s?.gpu?.power_w)],
        ['Bellek', vram, stale(s?.gpu?.vram_used_mib)],
        // Kilitli saat geri okunamıyorsa r9td'nin son istediği tavan.
        ['En yüksek', mhz(s ? (val(s.gpu.locked_clock_mhz) ?? app.policy?.last?.gpu_max_mhz ?? null) : null), false],
        ['Fan', num(s?.fans?.gpu_rpm, 'RPM'), stale(s?.fans?.gpu_rpm, 40000)],
      ],
    },
  ]);

  const boost = $derived(val(s?.cpu?.boost));
  const boostWhy = $derived(
    !ctl ? ctlReason : !cap('cpu_boost').ok ? cap('cpu_boost').reason : boost == null ? 'Boost durumu okunamıyor' : '',
  );
</script>

<div class="home" class:plain={!prefs.eye}>
  <h1 class="sr" aria-live="polite">{activeName || 'Ana ekran'}</h1>
  {#if prefs.eye}
    <section class="hero">
      <Eye look={prefs.look} follow={prefs.follow} light={prefs.light} temp={val(s?.cpu?.ec_temp_c)} {blinkKey} />
    </section>
  {/if}

  {#if groups.length}
    <!-- svelte-ignore a11y_interactive_supports_focus -->
    <div class="groups" role="radiogroup" aria-label="Mod" onkeydown={arrows}>
      {#each groups as g (g.id)}
        <section class="pn modes">
          <h2>{g.title}</h2>
          {#each g.items as p (p.key)}
            {@const why = blocked(p.key)}
            {@const busy = pendingKey === p.key}
            <button
              type="button"
              class="md"
              role="radio"
              data-key={p.key}
              aria-checked={active === p.key}
              aria-busy={busy}
              tabindex={tabKey === p.key ? 0 : -1}
              disabled={!!why}
              title={why || undefined}
              onfocus={() => (focusKey = p.key)}
              onclick={() => apply(p.key)}
            >
              <i></i>
              <div><b>{p.name}</b><span>{p.short}</span></div>
              <em>{busy ? 'Uygulanıyor…' : p.settings?.boost_enabled == null ? '' : p.settings.boost_enabled ? 'Boost açık' : 'Boost kapalı'}</em>
            </button>
          {/each}
        </section>
      {/each}
    </div>
  {:else}
    <section class="pn none">Mod listesi r9td'den alınamadı.</section>
  {/if}

  {#if userProfile}
    <p class="user">Şu an kayıtlı mod etkin: <b>{userProfile}</b></p>
  {/if}

  <section class="pn live">
    {#each panels as p (p.id)}
      {@const t = val(p.temp)}
      {@const hot = t != null && t >= 80}
      <div class="mt">
        <h2>{p.title}</h2>
        <div class="temp" class:hot class:old={stale(p.temp)}>
          {#if t == null}—{:else}{Math.round(t)}<small>°C{hot ? ', sıcak' : ''}</small>{/if}
        </div>
        <dl class="st">
          {#each p.rows as [name, value, old] (name)}
            <div><dt>{name}</dt><dd class:old title={old ? 'Eski değer' : undefined}>{value}</dd></div>
          {/each}
        </dl>
        <div class="extra">
          {#if p.id === 'cpu'}
            <span>CPU boost</span>
            <Switch
              checked={boost === true}
              label="CPU boost"
              disabled={!ctl || !cap('cpu_boost').ok || boost == null}
              title={boostWhy}
              onchange={(enabled) => control('boost', { enabled }, { key: 'boost' })}
            />
          {:else}
            <span>Kullanım</span>
            <b>{val(s?.gpu?.util_gpu_pct) == null ? '—' : `%${fmt(val(s.gpu.util_gpu_pct))}`}</b>
          {/if}
        </div>
      </div>
    {/each}
    <div class="cw"><HistoryChart /></div>
  </section>
</div>

<style>
  .home { max-width: 1240px; min-height: 100%; margin: 0 auto; padding: 20px 12px; display: flex; flex-direction: column; gap: 12px; }
  h2 { font-size: 15px; line-height: 22px; font-weight: 600; margin: 0; }
  .hero { position: relative; flex: 1 1 0; min-height: 180px; border-radius: 12px; background: var(--panel); overflow: hidden; }

  .groups { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .modes { padding: 14px 8px 8px; }
  .modes h2 { padding: 0 12px 8px; }
  .md {
    display: grid; grid-template-columns: 18px minmax(0, 1fr) auto; column-gap: 12px; align-items: center;
    width: 100%; height: 44px; padding: 0 12px; margin: 0; border: 0; border-radius: 8px; background: none; box-shadow: none;
    font: inherit; color: inherit; text-align: left;
  }
  .md:hover:not(:disabled) { background: var(--hair); }
  .md[aria-checked='true'], .md[aria-checked='true']:hover:not(:disabled) { background: var(--up); }
  .md:disabled { opacity: 0.45; }
  .md:focus-visible { outline: 2px solid var(--t1); outline-offset: -2px; }
  .md i { width: 18px; height: 18px; border-radius: 50%; box-shadow: inset 0 0 0 1.5px var(--t3); display: grid; place-items: center; }
  .md[aria-checked='true'] i { background: var(--red2); box-shadow: none; }
  .md[aria-checked='true'] i::after { content: ''; width: 6px; height: 6px; border-radius: 50%; background: var(--t1); }
  .md[aria-busy='true'] i { box-shadow: inset 0 0 0 2px var(--red2); }
  .md div { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .md b { font-weight: 500; margin-right: 10px; }
  .md span { color: var(--t2); }
  .md em { font-style: normal; color: var(--t3); font-size: 13px; white-space: nowrap; }
  .md[aria-checked='true'] em { color: var(--t2); }
  .none { color: var(--t2); }
  .user { margin: 0; padding: 0 4px; color: var(--t2); font-size: 13px; }
  .user b { color: var(--t1); font-weight: 500; }

  .live { display: grid; grid-template-columns: 212px 212px minmax(0, 1fr); grid-template-rows: minmax(0, 1fr); flex: none; height: clamp(266px, 32vh, 430px); padding: 18px 20px; }
  .mt { padding-right: 20px; display: flex; flex-direction: column; min-height: 0; }
  .mt + .mt { border-left: 1px solid var(--hair); padding-left: 20px; }
  .cw { border-left: 1px solid var(--hair); padding-left: 20px; min-width: 0; min-height: 0; }
  .temp { font-size: 44px; line-height: 1.1; font-weight: 600; letter-spacing: -0.03em; }
  .temp small { font-size: 18px; font-weight: 500; color: var(--t2); letter-spacing: 0; margin-left: 3px; }
  .temp.hot { color: var(--hot); }
  .old { color: var(--t3); }
  .st { margin: 6px 0 0; flex: 1; display: flex; flex-direction: column; justify-content: space-evenly; }
  .st div { display: flex; justify-content: space-between; gap: 8px; line-height: 24px; font-size: 13px; }
  .st dt { color: var(--t2); }
  .st dd { margin: 0; font-weight: 500; white-space: nowrap; }
  .extra { display: flex; align-items: center; justify-content: space-between; font-size: 13px; color: var(--t2); min-height: 30px; margin-top: 2px; }
  .extra b { font-weight: 500; color: var(--t1); }
  .home.plain .live { height: clamp(300px, 50vh, 460px); }

  @media (min-height: 1100px) {
    .home { max-width: 1480px; }
    .md { height: 54px; }
    .modes { padding: 18px 8px 10px; }
    .temp { font-size: 56px; }
    .st div { line-height: 36px; font-size: 14px; }
  }
  @media (max-aspect-ratio: 115/100), (max-width: 1000px) {
    .hero { flex: none; height: 260px; }
  }
  @media (max-width: 1060px) {
    .live, .home.plain .live { grid-template-columns: 1fr 1fr; grid-template-rows: auto auto; height: auto; row-gap: 16px; }
    .cw { grid-column: 1 / -1; border: 0; padding: 0; height: 230px; }
  }
  @media (max-width: 1060px) {
    .modes { padding-left: 6px; padding-right: 6px; }
    .md { column-gap: 8px; padding: 0 8px; }
    .md b { margin-right: 6px; }
    .md em { font-size: 12px; }
  }
  @media (max-width: 980px) {
    .md span { display: none; }
  }
  @media (max-width: 860px) {
    .groups { grid-template-columns: 1fr; }
    .hero { height: 220px; }
  }
</style>

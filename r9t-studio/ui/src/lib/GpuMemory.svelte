<script>
  // Ekran kartı belleği: kimin tuttuğu (ada göre toplu) ve süreç kapatma.
  // NVML listesi yalnız bileşen görünürken 5 sn'de bir okunur (`every`).
  import { app, val, fmt, session, every, toast } from './state.svelte.js';
  import Confirm from './ui/Confirm.svelte';
  import { ownPids, loadOwnPids } from './own.svelte.js';

  const TONES = ['var(--red2)', 'var(--sand)', 'var(--red)', 'var(--hot)', 'var(--line)'];
  const REST = 'var(--t3)';

  const s = $derived(app.snap);
  let gpu = $state.raw(null);
  let open = $state({});

  async function load() {
    await loadOwnPids();
    try {
      gpu = await session('gpu_processes', {}, { notify: false });
    } catch (e) {
      gpu = { processes: [], error: e?.message ?? String(e) };
    }
  }
  $effect(() => every(5000, load));

  // C+G süreç NVML'de iki satır, aynı bellekle gelir: PID başına bir kez say.
  const groups = $derived.by(() => {
    const byPid = new Map();
    for (const p of gpu?.processes ?? []) {
      const prev = byPid.get(p.pid);
      const kinds = [...new Set([...(prev?.kinds ?? []), p.kind])];
      const best = !prev || (p.used_mib ?? -1) > (prev.used_mib ?? -1) ? p : prev;
      byPid.set(p.pid, { ...best, kinds });
    }
    const byName = new Map();
    for (const p of byPid.values()) {
      const name = p.name ?? '?';
      const g = byName.get(name) ?? { name, mib: null, procs: [] };
      if (p.used_mib != null) g.mib = (g.mib ?? 0) + p.used_mib;
      g.procs.push(p);
      byName.set(name, g);
    }
    const list = [...byName.values()].sort((a, b) => (b.mib ?? -1) - (a.mib ?? -1));
    return list.map((g, i) => ({ ...g, color: TONES[i] ?? REST, procs: g.procs.sort((a, b) => (b.used_mib ?? -1) - (a.used_mib ?? -1)) }));
  });

  const used = $derived(val(s?.gpu?.vram_used_mib));
  const total = $derived(val(s?.gpu?.vram_total_mib));
  // Süreçlere düşmeyen bellek: parçalar toplamı kullanılan belleği versin.
  const rest = $derived(used == null || !gpu?.processes?.length ? 0 : Math.max(0, used - groups.reduce((n, g) => n + (g.mib ?? 0), 0)));
  const segments = $derived(
    used == null || total == null
      ? []
      : [
          ...groups.filter((g) => g.mib > 0).map((g) => ({ key: g.name, label: g.name, mib: g.mib, color: g.color })),
          ...(rest > 0 ? [{ key: '\0rest', label: 'Diğer', mib: rest, color: REST }] : []),
        ],
  );
  const free = $derived(used == null || total == null ? 0 : Math.max(0, total - Math.max(used, segments.reduce((n, x) => n + x.mib, 0))));

  // Kart boyutu yuvarlanır: 8151 MiB "8 GB"dır.
  const gb = (mib) => fmt(Math.round(mib / 1024));
  const summary = $derived(used == null || total == null ? '— dolu' : `${fmt(used / 1024, 1)} / ${gb(total)} GB dolu`);
  const runtime = $derived(val(s?.gpu?.runtime_status) ?? gpu?.runtime_status ?? null);
  const runtimeName = $derived(runtime == null ? '—' : runtime === 'active' ? 'Uyanık' : runtime === 'suspended' ? 'Uyuyor' : runtime);
  const util = $derived(val(s?.gpu?.util_gpu_pct));

  const mb = (v) => (v == null ? '—' : `${fmt(v)} MB`);
  const canKill = (p) => !!p.killable && p.start_time != null && !ownPids.has(p.pid);
  const kinds = (p) => p.kinds.map((k) => (k === 'G' ? 'grafik' : 'hesaplama')).join(' ve ');
  const empty = $derived(
    !gpu ? 'Süreçler okunuyor…' : gpu.error ? `Ekran kartı süreçleri okunamadı: ${gpu.error}` : runtime === 'suspended' ? 'Ekran kartı uyuyor.' : 'Ekran kartını kullanan süreç yok.',
  );

  async function kill(p) {
    try {
      const r = await session('kill_process', { pid: p.pid, start_time: p.start_time });
      toast(r.message || `${p.name} kapatıldı`);
      await load();
    } catch {
      /* bildirim gösterildi */
    }
  }
</script>

{#snippet action(p)}
  {#if ownPids.has(p.pid)}
    <span class="kept t3">Bu uygulama</span>
  {:else if canKill(p)}
    <Confirm label="Kapat" confirmLabel="Evet, kapat" onconfirm={() => kill(p)} />
  {:else}
    <span class="kept t3" title="Masaüstü bileşeni ya da başka kullanıcının süreci; kapatılmaz">Korunur</span>
  {/if}
{/snippet}

<section class="pn">
  <div class="bar"><h2>Ekran kartı belleği</h2><span class="t2">{summary}</span></div>
  <div class="stk" role="img" aria-label="Ekran kartı belleği, {summary}">
    {#each segments as x (x.key)}
      <i data-mib={x.mib} title="{x.label}, {mb(x.mib)}" style:flex="{x.mib} 1 0" style:background={x.color}></i>
    {/each}
    {#if free > 0}<i class="free" style:flex="{free} 1 0"></i>{/if}
  </div>

  <ul>
    {#each groups as g (g.name)}
      {@const single = g.procs.length === 1}
      <li class="grp">
        <div class="li">
          <span class="name" title={single ? `PID ${g.procs[0].pid}, ${kinds(g.procs[0])}` : undefined}>
            <i class="dot" style:background={g.color}></i>{g.name}{single ? '' : ` ×${g.procs.length}`}
          </span>
          <div class="c">
            <b>{mb(g.mib)}</b>
            <span class="slot">
              {#if single}
                {@render action(g.procs[0])}
              {:else if g.procs.some(canKill)}
                <button type="button" class="btn s" aria-expanded={!!open[g.name]} aria-label="{g.name} süreçlerini {open[g.name] ? 'gizle' : 'göster'}" onclick={() => (open[g.name] = !open[g.name])}>{open[g.name] ? 'Gizle' : 'Seç'}</button>
              {:else}
                <span class="kept t3">{g.procs.every((p) => ownPids.has(p.pid)) ? 'Bu uygulama' : 'Korunur'}</span>
              {/if}
            </span>
          </div>
        </div>
        {#if !single && open[g.name]}
          <ul class="sub">
            {#each g.procs as p (`${p.pid}-${p.start_time}`)}
              <li class="li">
                <span class="name t2">PID {p.pid}, {kinds(p)}</span>
                <div class="c"><b>{mb(p.used_mib)}</b><span class="slot">{@render action(p)}</span></div>
              </li>
            {/each}
          </ul>
        {/if}
      </li>
    {:else}
      <li class="t2 none">{app.session ? empty : 'Süreç listesi için r9t-session gerekli.'}</li>
    {/each}
    {#if rest > 0}
      <li class="li" title="Süreç listesinde görünmeyen bellek (sürücü ve çerçeve arabelleği)">
        <span class="name"><i class="dot" style:background={REST}></i>Diğer</span>
        <div class="c"><b>{mb(rest)}</b><span class="slot"></span></div>
      </li>
    {/if}
  </ul>

  <div class="li"><span class="t2">Kullanım</span><b>{util == null ? '—' : `%${fmt(util)}`}</b></div>
  <div class="li"><span class="t2">Durum</span><b>{runtimeName}</b></div>
  <p class="t2 why">Ekran bu karta bağlı olduğu için ekran kartı tamamen uyuyamaz.</p>
</section>

<style>
  .stk { display: flex; gap: 2px; height: 14px; margin: 14px 0 8px; border-radius: 4px; overflow: hidden; background: var(--up2); }
  .stk i { min-width: 3px; }
  .stk .free { background: var(--up2); }
  ul { list-style: none; padding: 0; margin-bottom: 14px; }
  .grp + .grp, .grp + li { border-top: 1px solid var(--hair); }
  .grp > .li { border-top: 0; }
  .sub { margin: 0 0 4px 20px; }
  .name { display: flex; align-items: center; min-width: 0; overflow-wrap: anywhere; }
  .dot { width: 10px; height: 10px; border-radius: 3px; margin-right: 10px; flex: none; }
  .li .c { max-width: none; }
  /* app.css `.pn .li:last-child` her satırı kısaltmasın (her biri kendi `li`sinde). */
  .pn ul .li { margin-bottom: 0; }
  .slot { min-width: 66px; display: flex; justify-content: flex-end; }
  .kept { font-size: 13px; }
  .none { padding: 8px 0; }
  .why { font-size: 13px; margin-top: 12px; }
</style>

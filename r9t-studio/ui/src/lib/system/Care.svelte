<script>
  import { invoke } from '@tauri-apps/api/core';
  import { app, fmt, isShadow, session, read, every, toast } from '../state.svelte.js';
  import { compareSleep } from '../sleep.js';
  import Panel from '../ui/Panel.svelte';
  import Row from '../ui/Row.svelte';
  import Confirm from '../ui/Confirm.svelte';
  import { SESSION_REASON } from './common.js';
  import { ownPids, loadOwnPids } from '../own.svelte.js';

  // ---------- Uyku (yalnız okur; uykuyu başlatmaz) ----------
  let now = $state(null);
  let base = $state(null);
  $effect(() =>
    every(10000, async () => {
      try {
        now = await invoke('sleep_snapshot');
      } catch {
        /* sonraki turda yeniden denenir */
      }
    }),
  );
  invoke('sleep_baseline')
    .then((b) => (base = b))
    .catch(() => {});
  async function saveBaseline() {
    try {
      const snap = await invoke('sleep_snapshot');
      base = await invoke('sleep_baseline', { save: snap });
      now = snap; // karşılaştırma "saat geri gitti" demesin
      toast('Uyku öncesi ölçüm kaydedildi. Uyuyup uyandıktan sonra bu sayfaya dönün.');
    } catch (e) {
      toast(String(e?.message ?? e), 'bad', 7000);
    }
  }
  const result = $derived(base && now ? compareSleep(base, now) : null);
  function duration(sec) {
    if (sec == null) return '—';
    if (sec < 60) return `${fmt(sec, 1)} sn`;
    const m = Math.round(sec / 60);
    return m < 60 ? `${m} dk` : `${Math.floor(m / 60)} sa ${m % 60} dk`;
  }
  const loss = $derived(
    result?.loss_w == null ? '—' : `${fmt(result.loss_w, 2)} W${result.loss_pct_h == null ? '' : `, saatte %${fmt(result.loss_pct_h, 1)}`}`,
  );

  // ---------- Süreçler ----------
  // r9t-session bunları (ve başkasının süreçlerini) kapatmayı reddeder; liste procs.rs ile aynı.
  const PROTECTED = [
    'Hyprland', 'Xwayland', 'kwin_wayland', 'kwin_x11', 'plasmashell', 'xdg-desktop-portal', 'xdg-desktop-portal-hyprland',
    'xdg-desktop-portal-kde', 'polkit-kde-authentication-agent-1', 'hyprpolkitagent', 'waybar', 'pipewire', 'wireplumber',
    'pipewire-pulse', 'systemd', 'dbus-daemon', 'dbus-broker', 'r9t-session', 'sddm', 'gdm', 'Xorg', 'r9td', 'r9t-studio',
  ].map((n) => n.slice(0, 15));
  let procs = $state(null);
  let table = null;
  $effect(() =>
    every(2500, async () => {
      // Onay sorulurken satırlar yer değiştirmesin.
      if (table?.querySelector('.confirm')) return;
      await loadOwnPids();
      try {
        procs = await invoke('processes', { limit: 12 });
      } catch {
        /* sonraki turda yeniden denenir */
      }
    }),
  );
  async function kill(p) {
    try {
      const r = await session('kill_process', { pid: p.pid, start_time: p.start_time });
      toast(r?.message || `${p.name} kapatıldı`);
      procs = await invoke('processes', { limit: 12 });
    } catch {
      /* bildirim gösterildi */
    }
  }
  const mb = (b) => (b == null ? '—' : b >= 1 << 30 ? `${fmt(b / (1 << 30), 2)} GB` : `${fmt(b / (1 << 20))} MB`);

  // ---------- Servis ve günlük ----------
  const device = $derived(app.caps?.probe?.device);
  const capabilities = $derived(app.caps?.probe?.capabilities ?? []);
  const daemonDetail = $derived(
    !app.connected ? (app.daemonError ?? '') : app.hello ? `Sürüm ${app.hello.version}, protokol ${app.hello.protocol_version}` : '',
  );
  const CAPS = {
    fan_read: 'Fan okuma', fan_control: 'Fan denetimi', ec_fast_path: 'Hızlı fan okuma', rgb: 'Klavye ışığı', rgb_buffered: 'Klavyeye tek seferde kare yazma',
    gpu_telemetry: 'Ekran kartı ölçümleri', gpu_locked_clocks: 'Ekran kartı hız sınırı', package_power: 'İşlemci güç ölçümü', battery: 'Pil bilgisi',
    power_profile: 'Güç profili', cpu_boost: 'İşlemci boost', cpu_epp: 'İşlemci güç tercihi', cpu_limit: 'İşlemci hız sınırı',
    cpu_ppt: 'İşlemci watt sınırı', fn_lock: 'Fn kilidi', camera: 'Kamera', charge_limit: 'Şarj eşiği',
  };

  let events = $state([]);
  $effect(() =>
    every(10000, async () => {
      try {
        events = (await read('events', { limit: 15 })).events ?? [];
      } catch {
        events = [];
      }
    }),
  );
  const METHODS = {
    auto: 'Fanlar otomatik', fan_boost: 'Fanlar tam hız', fan_preset: 'Fan ayarı', manual: 'Fanlar elle', curve: 'Fan eğrisi', fan: 'Fan',
    power: 'Güç profili', boost: 'İşlemci boost', cpu_boost: 'İşlemci boost', cpu_limit: 'İşlemci hız sınırı', thermal_preset: 'Mod seçimi',
    profile: 'Ayar uygulama', apply_profile: 'Kayıtlı mod uygulama', scenario: 'Senaryo', rgb: 'Klavye rengi', rgb_map: 'Klavye haritası',
    rgb_brightness: 'Klavye parlaklığı', rgb_effect: 'Klavye efekti', fn_lock: 'Fn kilidi', camera: 'Kamera', charge_limit: 'Şarj eşiği',
    temperature_target: 'Sıcaklık hedefi', temperature_target_stop: 'Sıcaklık hedefi kapatma', configure: 'Kurallar kaydedildi',
    automation: 'Otomasyon', automation_pause: 'Otomasyon duraklatma', automation_resume: 'Otomasyon sürdürme', restore: 'Ayarları geri yükleme',
    sleep: 'Uykuya geçiş', resume: 'Uyanma', stall: 'Fan durması', stop: 'Servis kapanışı',
  };
  const recent = $derived([...events].sort((a, b) => (b.time_ms ?? b.t_ms ?? 0) - (a.time_ms ?? a.t_ms ?? 0)));
  const time = (ms) => (ms ? new Date(ms).toLocaleTimeString('tr-TR') : '—');
</script>

<div class="cols2">
  <div class="stack">
    <Panel title="Uyku">
      <Row label="Başarılı uyku"><b title="Uyku türü: {now?.mem_sleep ?? '—'}">{now?.stats?.success ?? '—'}</b></Row>
      <Row label="Hatalı uyku"><b>{now?.stats?.fail ?? '—'}</b></Row>
      <Row label="Son derin uyku"><b>{duration(now?.stats?.last_hw_sleep_us == null ? null : now.stats.last_hw_sleep_us / 1e6)}</b></Row>
      <Row label="Toplam derin uyku"><b>{duration(now?.stats?.total_hw_sleep_us == null ? null : now.stats.total_hw_sleep_us / 1e6)}</b></Row>
      <Row label="Son hata"><b class="wrap">{now ? (now.stats?.last_failed_dev || 'Yok') : '—'} {now?.stats?.last_failed_step ?? ''}</b></Row>
      <Row label="Pil"><b>{now?.battery?.energy_uwh == null ? '—' : `${fmt(now.battery.energy_uwh / 1e6, 2)} Wh`}</b></Row>
      <div class="act">
        <button type="button" class="btn s" onclick={saveBaseline}>Uyku öncesi ölçümü kaydet</button>
        {#if base?.time}<span class="note">Kayıt: {new Date(base.time * 1000).toLocaleString('tr-TR')}</span>{/if}
      </div>
    </Panel>

    <Panel title="Son uyku ölçümü">
      {#if !result}
        <p class="note empty">Henüz ölçüm yok. Uyutmadan önce yukarıdaki düğmeyle kaydet.</p>
      {:else}
        <Row label="Süre"><b>{duration(result.duration_s)}</b></Row>
        <Row label="Uyku sayısı artışı"><b>{result.suspend_delta ?? '—'}</b></Row>
        <Row label="Derin uykuda geçen"><b>{result.hw_ratio == null ? '—' : `%${fmt(result.hw_ratio * 100)}`}</b></Row>
        <Row label="Pil kaybı"><b>{loss}</b></Row>
        {#if !result.valid}<p class="note invalid">Bu ölçüm geçerli değil.</p>{/if}
        {#each result.warnings as w (w)}<p class="note">{w}</p>{/each}
      {/if}
    </Panel>

    <Panel title="Servis">
      <Row label="Arka plan servisi"><b title={daemonDetail}>{!app.connected ? 'Çalışmıyor' : isShadow() ? 'Salt okunur' : 'Çalışıyor'}</b></Row>
      <Row label="Oturum yardımcısı"><b title={app.sessionError ?? ''}>{app.session ? 'Çalışıyor' : 'Çalışmıyor'}</b></Row>
      {#if app.connected && app.hello}<p class="note">{daemonDetail}</p>{/if}
      <details>
        <summary>Desteklenen özellikler</summary>
        {#each capabilities as c (c.id)}
          <Row label={CAPS[c.id] ?? c.id} hint={c.reason ?? ''}><b title={c.id} class:t3={!c.available}>{c.available ? 'Var' : 'Yok'}</b></Row>
        {:else}
          <p class="note empty">Özellik bilgisi alınamadı.</p>
        {/each}
        {#if device}<p class="note">{device.vendor} {device.product}, BIOS {device.bios}, çekirdek {device.kernel}</p>{/if}
      </details>
      <details>
        <summary>Günlük</summary>
        {#each recent as e, i (i)}
          <Row label="{time(e.time_ms ?? e.t_ms)}  {METHODS[e.method] ?? e.method}" hint={e.message ?? ''}><b title={e.method} class:bad={!e.ok}>{e.ok ? 'Tamam' : 'Hata'}</b></Row>
        {:else}
          <p class="note empty">Olay yok.</p>
        {/each}
      </details>
    </Panel>
  </div>

  <Panel title="En çok kaynak kullananlar">
    <div bind:this={table}>
      <table class="tb">
        <thead>
          <tr>
            <th>Süreç</th>
            <th title="Bir çekirdek %100 sayılır">İşlemci</th>
            <th>Bellek</th>
            <th><span class="sr">İşlem</span></th>
          </tr>
        </thead>
        <tbody>
          {#each procs?.processes ?? [] as p (p.pid)}
            <tr data-pid={p.pid}>
              <td class="name" title="PID {p.pid}">{p.name}</td>
              <td>%{fmt(p.cpu_pct, 1)}</td>
              <td>{mb(p.rss)}</td>
              <td class="do">
                {#if ownPids.has(p.pid)}
                  <span class="t3">Bu uygulama</span>
                {:else if PROTECTED.includes(p.name)}
                  <span class="t3">Korunur</span>
                {:else}
                  <Confirm label="Kapat" confirmLabel="Evet, kapat" disabled={!app.session || p.start_time == null} title={app.session ? `${p.name} sürecini kapat` : SESSION_REASON} onconfirm={() => kill(p)} />
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    <p class="note">{procs?.total == null ? 'Süreç listesi okunamadı.' : `Toplam ${fmt(procs.total)} süreç. Yalnız ad, işlemci ve bellek okunur.`}</p>
  </Panel>
</div>

<style>
  .act { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; margin-top: 12px; }
  p.note { margin-top: 10px; }
  .empty { margin-bottom: 4px; }
  .invalid { color: var(--hot); }
  .wrap { overflow-wrap: anywhere; }
  .bad { color: var(--danger-text); }
  details { border-top: 1px solid var(--hair); padding: 10px 0 2px; margin-top: 8px; }
  summary { font-weight: 500; }
  details :global(.li > span:first-child) { overflow-wrap: anywhere; white-space: pre-wrap; }
  .tb th, .tb td { padding-left: 8px; }
  .tb th:first-child, .tb td:first-child { padding-left: 0; }
  .name { color: var(--t1); max-width: 0; width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tb td:not(:first-child) { white-space: nowrap; }
</style>

<script>
  import { app, val, fmt, cap, canControl, control, session, refreshSession } from '../state.svelte.js';
  import Panel from '../ui/Panel.svelte';
  import Row from '../ui/Row.svelte';
  import Switch from '../ui/Switch.svelte';
  import Slider from '../ui/Slider.svelte';
  import { CTL_REASON, SESSION_REASON } from './common.js';
  import { latest } from '../latest.js';

  const s = $derived(app.snap);
  const sess = $derived(app.session);
  const ctl = $derived(canControl());

  refreshSession();

  // ---------- Pil ----------
  const bat = $derived(s?.power?.battery);
  const pct = $derived(val(bat?.percent));
  const STATUS = { Charging: 'Şarj oluyor', Discharging: 'Boşalıyor', Full: 'Dolu', 'Not charging': 'Şarj olmuyor' };
  const status = $derived.by(() => {
    const st = val(bat?.status), ac = val(s?.power?.ac_online);
    const parts = [st == null ? null : (STATUS[st] ?? st), ac == null ? null : ac ? 'prizde' : 'pilde'].filter(Boolean);
    const text = parts.join(', ');
    return text ? text[0].toLocaleUpperCase('tr-TR') + text.slice(1) : '—';
  });
  const energy = $derived(val(bat?.energy_wh) == null ? '—' : `${fmt(val(bat.energy_wh), 1)} / ${fmt(val(bat.full_wh), 1)} Wh`);
  const health = $derived.by(() => {
    const f = val(bat?.full_wh), d = val(bat?.design_wh);
    return f != null && d ? `%${fmt((f / d) * 100)}` : '—';
  });
  const chargeNote = $derived(cap('charge_limit').ok ? 'Şarj eşiği destekleniyor' : `Şarj eşiği yok: ${cap('charge_limit').reason}`);

  function usbText(p) {
    const on = val(p.online);
    if (on == null) return '—';
    if (!on) return 'Bağlı değil';
    const v = val(p.voltage_v), a = val(p.current_a);
    return `${fmt(v, 1, 'V')}, ${fmt(a, 2, 'A')}, ${fmt(v != null && a != null ? v * a : null, 1, 'W')}`;
  }

  // ---------- Sıcaklıklar (hwmon indeksine değil, sürücü ve aygıta göre) ----------
  const sensors = $derived(s?.sensors ?? []);
  const ddr = $derived(sensors.filter((x) => x.chip === 'spd5118'));
  const nvme = $derived.by(() => {
    const byDev = new Map();
    for (const x of sensors.filter((x) => x.chip === 'nvme')) {
      const dev = x.id.split(':').slice(1, -1).join(':') || x.id;
      const e = byDev.get(dev) ?? { dev, composite: null, max: null };
      if (x.label === 'Composite') e.composite = x.value_c;
      const v = val(x.value_c);
      if (v != null && (e.max == null || v > e.max)) e.max = v;
      byDev.set(dev, e);
    }
    return [...byDev.values()];
  });
  const others = $derived(sensors.filter((x) => x.chip !== 'spd5118' && x.chip !== 'nvme'));
  const deg = (f) => fmt(val(f), 0, '°C');

  // ---------- Ses ----------
  const AUDIO = [
    ['volume', 'Hoparlör', 'set_volume'],
    ['mic', 'Mikrofon', 'set_mic_volume'],
  ];
  let level = $state({ volume: null, mic: null });
  let held = {};
  $effect(() => {
    for (const [k] of AUDIO) {
      const v = sess?.[k]?.[0];
      if (!held[k]) level[k] = v ?? null;
    }
  });
  async function sessionSet(method, params) {
    try {
      await session(method, params);
    } catch {
      /* bildirim gösterildi */
    }
    await refreshSession();
  }
  const send = (k, method, percent) =>
    latest(k, percent, async (value) => {
      await sessionSet(method, { percent: value });
      // Sürgü bu arada yeniden oynatıldıysa okunan değer onu ezmesin.
      if (level[k] === value) held[k] = false;
    });

  const fnLock = $derived(val(s?.fn_lock));
  const camera = $derived(val(s?.camera));
  const why = (id, value) => (!ctl ? CTL_REASON : !cap(id).ok ? cap(id).reason : value == null ? 'Durum okunamıyor' : '');
</script>

<div class="cols2">
  <div class="stack">
    <Panel title="Pil">
      <div class="big">{pct == null ? '—' : `%${fmt(pct)}`}</div>
      <div class="mb"><i style:width="{pct ?? 0}%"></i></div>
      <div class="list" title={chargeNote}>
        <Row label="Durum"><b>{status}</b></Row>
        <Row label="Enerji"><b>{energy}</b></Row>
        <Row label="Sağlık"><b title="Dolu kapasite / tasarım kapasitesi">{health}</b></Row>
        <Row label="Güç"><b>{fmt(val(bat?.power_w), 1, 'W')}</b></Row>
        <Row label="Gerilim"><b>{fmt(val(bat?.voltage_v), 1, 'V')}</b></Row>
      </div>
    </Panel>

    <Panel title="USB-C güç">
      {#each s?.power?.usb_pd ?? [] as p, i (p.name)}
        <Row label="Bağlantı {i + 1}"><b title={p.name}>{usbText(p)}</b></Row>
      {:else}
        <p class="note">USB-C güç kaynağı bilgisi yok.</p>
      {/each}
    </Panel>

    <Panel title="Diğer sıcaklıklar">
      {#each ddr as d, i (d.id)}
        <Row label="Bellek {i + 1}"><b>{deg(d.value_c)}</b></Row>
      {/each}
      {#each nvme as n, i (n.dev)}
        <Row label="Disk {i + 1}"><b title="{n.dev}, en sıcak algılayıcı {fmt(n.max, 0, '°C')}">{deg(n.composite)}</b></Row>
      {/each}
      {#if !ddr.length && !nvme.length}
        <p class="note">Bellek ve disk sıcaklığı okunamadı.</p>
      {/if}
      {#if others.length}
        <details>
          <summary>Diğer algılayıcılar</summary>
          {#each others as x (x.id)}
            <Row label="{x.chip} {x.label ?? ''}"><b title={x.id}>{deg(x.value_c)}</b></Row>
          {/each}
        </details>
      {/if}
    </Panel>
  </div>

  <div class="stack">
    <Panel title="Ses">
      {#if !sess}<p class="note">r9t-session çalışmıyor; ses ayarlanamıyor.</p>{/if}
      {#each AUDIO as [k, name, method] (k)}
        <div class="audio">
          <span>{name}{#if sess?.[k]?.[1]}<small>Sessizde</small>{/if}</span>
          <Slider
            bind:value={level[k]}
            label={name}
            disabled={level[k] == null}
            format={(v) => (v == null ? '—' : `%${v}`)}
            oninput={() => (held[k] = true)}
            onchange={(v) => send(k, method, v)} />
        </div>
      {/each}
    </Panel>

    <Panel title="Bağlantı ve aygıtlar">
      {#each [['wifi', 'Wi-Fi'], ['bluetooth', 'Bluetooth']] as [k, name] (k)}
        <Row label={name} big>
          {#if sess && sess[k] == null}<span class="t3">Yok</span>{/if}
          <Switch
            checked={sess?.[k] === true}
            label={name}
            disabled={sess?.[k] == null}
            title={!sess ? SESSION_REASON : sess[k] == null ? 'Bu aygıt bulunamadı' : ''}
            onchange={(enabled) => sessionSet(k, { enabled })} />
        </Row>
      {/each}
      <Row label="Uçak modu" hint="Wi-Fi ve Bluetooth birlikte">
        <button type="button" class="btn s" aria-label="Uçak modunu aç" disabled={!sess} title={sess ? '' : SESSION_REASON} onclick={() => sessionSet('airplane', { enabled: true })}>Aç</button>
        <button type="button" class="btn s" aria-label="Uçak modunu kapat" disabled={!sess} title={sess ? '' : SESSION_REASON} onclick={() => sessionSet('airplane', { enabled: false })}>Kapat</button>
      </Row>
      <Row label="Kamera" hint="Kapalıyken hiçbir uygulama göremez">
        {#if camera == null}<span class="t3">—</span>{/if}
        <Switch
          checked={camera === true}
          label="Kamera"
          disabled={!ctl || !cap('camera').ok || camera == null}
          title={why('camera', camera)}
          onchange={(enabled) => control('camera', { enabled }, { key: 'cam' })} />
      </Row>
      <Row label="Fn kilidi" hint="F tuşları Fn basmadan çalışır">
        {#if fnLock == null}<span class="t3">—</span>{/if}
        <Switch
          checked={fnLock === true}
          label="Fn kilidi"
          disabled={!ctl || !cap('fn_lock').ok || fnLock == null}
          title={why('fn_lock', fnLock)}
          onchange={(enabled) => control('fn_lock', { enabled }, { key: 'fn' })} />
      </Row>
    </Panel>
  </div>
</div>

<style>
  .big { font-size: 36px; font-weight: 600; letter-spacing: -0.02em; line-height: 1.2; margin-top: 6px; }
  .list { margin-top: 10px; }
  .audio { display: grid; grid-template-columns: 90px minmax(0, 1fr); align-items: center; gap: 12px; min-height: 52px; }
  .audio + .audio { border-top: 1px solid var(--hair); }
  .audio small { display: block; font-size: 13px; color: var(--t2); line-height: 18px; }
  summary { color: var(--t2); font-size: 13px; padding-top: 8px; border-top: 1px solid var(--hair); }
</style>

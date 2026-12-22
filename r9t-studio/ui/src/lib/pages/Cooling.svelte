<script module>
  // r9td sıcaklık hedefinin değerlerini bildirmez: bu oturumda gönderilen son
  // hedef sayfa değişse de hatırlanır.
  let lastTarget = null;
</script>

<script>
  import { untrack } from 'svelte';
  import { app, val, fmt, cap, canControl, control, refreshPolicy, POWER_NAMES, EPP_NAMES } from '../state.svelte.js';
  import { modes, activeKey, mhz } from '../modes.js';
  import { validate } from '../curve.js';
  import CurveEditor from '../CurveEditor.svelte';
  import PageHead from '../ui/PageHead.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import Slider from '../ui/Slider.svelte';
  import Switch from '../ui/Switch.svelte';
  import { latest } from '../latest.js';

  // r9t-protocol/src/presets.rs `fan_preset` eğrileri.
  const CURVES = [
    { value: 'quiet', label: 'Sessiz', points: [[60, 25], [70, 30], [78, 50], [85, 100]] },
    { value: 'balanced', label: 'Dengeli', points: [[45, 50], [60, 60], [75, 80], [85, 100]] },
    { value: 'cool', label: 'Serin', points: [[45, 60], [60, 75], [75, 90], [85, 100]] },
  ];
  const TABS = [
    { value: 'auto', label: 'Otomatik' },
    { value: 'curve', label: 'Eğri' },
    { value: 'manual', label: 'Elle' },
    { value: 'target', label: 'Hedef sıcaklık' },
  ];
  const POWER = [
    { value: 'power-saver', label: 'Tasarruf' },
    { value: 'balanced', label: 'Dengeli' },
    { value: 'performance', label: 'Performans' },
  ];
  const POWER_HINTS = {
    'power-saver': 'Pil uzun gider, en serin seçenek.',
    balanced: 'Boost kapalıysa kapalı kalır.',
    performance: 'Daha hızlı tepki, biraz daha sıcak. Boost kapalıysa kapalı kalır.',
  };
  const STATUS = {
    auto: 'Otomatik kullanılıyor.',
    curve: 'Bu eğri kullanılıyor.',
    manual: 'Bu hızlar kullanılıyor.',
    target: 'Bu hedef kullanılıyor.',
    boost: 'Fanlar tam hızda. Başka bir ayar seçip uygulayabilirsin.',
  };
  const ctlReason = 'r9td denetimde değil (gölge modu ya da bağlantı yok)';

  const s = $derived(app.snap);
  const ctl = $derived(canControl());
  const last = $derived(app.policy?.last);
  const readings = $derived(app.caps?.probe?.readings);
  // probe okuma hatasında düz "unavailable: ..." metni gelir; dizi değilse yok say.
  const limits = $derived(Array.isArray(readings?.cpu?.limits?.allowed) ? readings.cpu.limits.allowed : null);
  const eppChoices = $derived(Array.isArray(readings?.cpu?.epp_choices) ? readings.cpu.epp_choices : []);
  // r9t_fan min_duty (probe): 25, eski modülde 50.
  const floor = $derived(Number.isFinite(readings?.fan?.duty_floor) ? readings.fan.duty_floor : 50);

  const fanCap = $derived(cap('fan_control'));
  const fanOk = $derived(ctl && fanCap.ok);
  const fanWhy = $derived(!ctl ? ctlReason : fanCap.ok ? '' : fanCap.reason);
  const why = (id) => (!ctl ? ctlReason : cap(id).ok ? '' : cap(id).reason);

  const reason = $derived(s?.authority?.reason ?? '');
  const fanMode = $derived(val(s?.fans?.mode));

  // ---------- etkin durum (yalnız r9td'nin bildirdiği) ----------
  const activeTab = $derived.by(() => {
    if (reason.includes('sıcaklık hedefi')) return 'target';
    if (reason.includes('maksimum fan')) return 'boost';
    if (reason.startsWith('manuel')) return 'manual';
    if (reason.includes('fan eğrisi')) return 'curve';
    if (reason.includes('EC otomatik')) return 'auto';
    if (fanMode === 'manual') return ['curve', 'preset'].includes(last?.fan?.mode) ? 'curve' : 'manual';
    return fanMode ?? 'auto';
  });
  const active = $derived.by(() => {
    const f = last?.fan;
    const preset = f?.mode === 'preset' ? CURVES.find((c) => c.value === f.preset) : null;
    const points = f?.mode === 'curve' && Array.isArray(f.points) ? f.points : (preset ?? CURVES[1]).points;
    const said = /manuel %(\d+)\/%(\d+)/.exec(reason);
    const manual = said ? { cpu: Number(said[1]), gpu: Number(said[2]) } : f?.mode === 'manual' ? { cpu: f.cpu, gpu: f.gpu } : { cpu: 60, gpu: 60 };
    return {
      tab: activeTab,
      points,
      interpolation: f?.mode === 'curve' ? (f.interpolation ?? 'linear') : 'linear',
      manual,
      target: lastTarget ?? { cpu: 75, gpu: 75 },
    };
  });

  // ---------- kullanıcının taslağı: anlık görüntüler ezmez ----------
  // Uygulanmamış taslak `app`te durur: sayfa değişince kaybolmaz.
  let draft = $state.raw(app.coolingDraft);
  let sentAt = $state(null);
  $effect(() => {
    app.coolingDraft = sentAt == null ? draft : null;
  });
  const cur = $derived(draft ?? active);
  const tab = $derived(cur.tab === 'boost' ? 'auto' : cur.tab);

  const samePoints = (a, b) => a.length === b.length && a.every((p, i) => p[0] === b[i][0] && p[1] === b[i][1]);
  const samePair = (a, b) => a.cpu === b.cpu && a.gpu === b.gpu;
  const sameCurve = (a, b) => samePoints(a.points, b.points) && a.interpolation === b.interpolation;
  function differs(a, b) {
    if (a.tab !== b.tab) return true;
    if (a.tab === 'curve') return !sameCurve(a, b);
    if (a.tab === 'manual') return !samePair(a.manual, b.manual);
    if (a.tab === 'target') return !samePair(a.target, b.target);
    return false;
  }
  const dirty = $derived(!!draft && sentAt == null && differs(draft, active));

  $effect(() => {
    if (!draft) return;
    const reached = !differs(draft, active) && sameCurve(draft, active) && samePair(draft.manual, active.manual) && samePair(draft.target, active.target);
    // Gönderilen ayar birkaç saniyede görünmediyse r9td'nin söylediği geçerlidir.
    const expired = sentAt != null && (s?.taken_at_ms ?? 0) - sentAt > 4000;
    if (reached || expired) {
      draft = null;
      sentAt = null;
    }
  });

  // Kip başka yerden (tepsi, otomasyon) değişince kayıtlı fan ayarını da yenile.
  let seenReason = null;
  $effect(() => {
    const next = reason;
    untrack(() => {
      if (seenReason && next && next !== seenReason) refreshPolicy();
      seenReason = next || seenReason;
    });
  });

  function edit(patch) {
    draft = { ...(draft ?? active), ...patch };
    sentAt = null;
  }
  function revert() {
    draft = null;
    sentAt = null;
  }

  const preset = $derived(cur.interpolation === 'linear' ? (CURVES.find((c) => samePoints(c.points, cur.points))?.value ?? null) : null);
  const curveError = $derived(validate(cur.points));
  const manual = $derived({ cpu: Math.max(floor, cur.manual.cpu), gpu: Math.max(floor, cur.manual.gpu) });

  async function apply() {
    const d = draft;
    if (!d) return;
    const key = { key: 'fan' };
    let r;
    if (tab === 'auto') r = await control('auto', {}, key);
    else if (tab === 'curve') {
      r = preset
        ? await control('fan_preset', { preset }, key)
        : await control('curve', { points: d.points.map((p) => [p[0], p[1]]), interpolation: d.interpolation }, key);
    } else if (tab === 'manual') r = await control('manual', { cpu: manual.cpu, gpu: manual.gpu }, key);
    else {
      r = await control('temperature_target', { cpu: d.target.cpu, gpu: d.target.gpu }, key);
      if (r) lastTarget = { ...d.target };
    }
    if (r && draft === d) sentAt = s?.taken_at_ms ?? 0;
  }

  // ---------- başlık ----------
  // Sayı ile birimi ayrı satıra düşmesin (dar başlık).
  const degrees = (f) => (val(f) == null ? '—' : `${Math.round(val(f))}\u00a0°C`);
  const modeName = $derived.by(() => {
    const key = s ? activeKey(s) : null;
    return modes(app.caps).find((m) => m.key === key)?.name ?? '';
  });
  const sub = $derived(
    s ? `${modeName ? `${modeName} kullanılıyor, işlemci` : 'İşlemci'} ${degrees(s.cpu.ec_temp_c)}, ekran\u00a0kartı\u00a0${degrees(s.gpu.ec_temp_c)}` : '',
  );

  const fans = $derived([
    { name: 'İşlemci fanı', duty: val(s?.fans?.cpu_duty_pct), rpm: val(s?.fans?.cpu_rpm) },
    { name: 'Ekran kartı fanı', duty: val(s?.fans?.gpu_duty_pct), rpm: val(s?.fans?.gpu_rpm) },
  ]);

  // ---------- en yüksek hız: bırakınca gönderilir, en sağ = 0 = sınırsız ----------
  let pending = $state({});
  // Gönderilen değer yeni anlık görüntü gelene kadar gösterilir.
  const shown = (id) => {
    const p = pending[id];
    return p && (p.at == null || (s?.taken_at_ms ?? 0) <= p.at) ? p.value : null;
  };
  // Adıma oturmayan üst sınır da en sağa ulaşılabilsin.
  const top = (min, max, step) => min + Math.ceil((max - min) / step) * step;

  const speeds = $derived.by(() => {
    const gpuMax = val(s?.gpu?.max_clock_mhz);
    const gpuSet = val(s?.gpu?.locked_clock_mhz) ?? last?.gpu_max_mhz ?? null;
    return [
      { id: 'cpu', name: 'İşlemci', field: 'cpu_max_mhz', capId: 'cpu_limit', step: 50, min: limits?.[0] ?? null, max: limits?.[1] ?? null, real: val(s?.cpu?.max_freq_mhz) },
      { id: 'gpu', name: 'Ekran kartı', field: 'gpu_max_mhz', capId: 'gpu_locked_clocks', step: 15, min: 300, max: gpuMax, real: gpuSet },
    ].map((r) => {
      const usable = r.min != null && r.max != null;
      const end = usable ? top(r.min, r.max, r.step) : 100;
      const held = shown(r.id);
      const unlimited = r.real != null && (r.real === 0 || (usable && r.real >= r.max));
      const position = held ?? (!usable ? 0 : r.real == null || unlimited ? end : r.real);
      const text = (v) => {
        if (held != null) return v >= r.max ? 'Sınırsız' : mhz(v);
        return unlimited ? 'Sınırsız' : mhz(r.real);
      };
      return { ...r, usable, end, position, text, disabled: !ctl || !cap(r.capId).ok || !usable };
    });
  });

  function sendSpeed(r, v) {
    pending[r.id] = { value: v, at: null };
    return latest(`speed-${r.id}`, v, async (value) => {
      const at = app.snap?.taken_at_ms ?? 0;
      const ok = await control('profile', { settings: { [r.field]: value >= r.max ? 0 : value } }, { key: r.id });
      // Bu arada başka değer seçildiyse gösterilen odur.
      if (pending[r.id]?.value !== value) return;
      if (ok) pending[r.id] = { value, at };
      else delete pending[r.id];
    });
  }

  // ---------- gelişmiş ----------
  const epp = $derived(val(s?.cpu?.epp));
  const eppName = (e) => EPP_NAMES[e] ?? (e === 'default' ? 'Varsayılan' : e);
  async function setEpp(e) {
    const el = e.currentTarget;
    const r = await control('profile', { settings: { cpu_epp: el.value } }, { key: 'epp' });
    if (!r) el.value = val(app.snap?.cpu?.epp) ?? '';
  }
  const pstate = $derived.by(() => {
    const p = val(s?.gpu?.pstate);
    if (p == null) return '—';
    return `P${p}, ${p === 0 ? 'tam güç' : p <= 2 ? 'yüksek güç' : p <= 5 ? 'hafif yük' : 'dinleniyor'}`;
  });
  const power = $derived(val(s?.power?.profile));
</script>

<div class="pg">
  <PageHead title="Soğutma" {sub} />

  {#if !s}
    <section class="pn t2">Anlık görüntü bekleniyor…</section>
  {:else}
    <div class="cool">
      <section class="pn">
        <div class="bar">
          <Segmented label="Fan ayarı" options={TABS} value={cur.tab === 'boost' ? null : tab} disabled={!fanOk} onchange={(v) => edit({ tab: v })} />
          {#if tab === 'curve'}
            <Segmented label="Hazır eğri" options={CURVES} value={preset} disabled={!fanOk} onchange={(v) => edit({ tab: 'curve', points: CURVES.find((c) => c.value === v).points, interpolation: 'linear' })} />
          {/if}
        </div>

        {#if tab === 'auto'}
          <p class="t2 auto">Fan hızını bilgisayarın kendi denetleyicisi ayarlar. Eğri ve elle ayar kapalıdır.</p>
        {:else if tab === 'curve'}
          <CurveEditor
            points={cur.points}
            interpolation={cur.interpolation}
            cpuTemp={val(s.cpu.ec_temp_c)}
            gpuTemp={val(s.gpu.ec_temp_c)}
            disabled={!fanOk}
            title={fanWhy}
            {floor}
            onchange={(points) => edit({ tab: 'curve', points })} />
          <div class="key legend">
            <span><i></i>İşlemci şu an</span>
            <span><i class="g"></i>Ekran kartı şu an</span>
            <span class="guard" title="Çift tık nokta ekler, sağ tık ya da Delete siler, ok tuşları ince ayar yapar. 2 ile 10 nokta, en geç 90 °C'de %100.">İşlemci 90 °C ya da ekran kartı 84 °C olursa fanlar tam hıza çıkar.</span>
          </div>
        {:else if tab === 'manual'}
          {#each [['cpu', 'İşlemci fanı'], ['gpu', 'Ekran kartı fanı']] as [k, name] (k)}
            <div class="field">
              <span class="t2">{name}</span>
              <Slider label={name} min={floor} max={100} value={manual[k]} disabled={!fanOk} format={(v) => `%${v}`} oninput={(v) => edit({ tab: 'manual', manual: { ...manual, [k]: v } })} />
            </div>
          {/each}
          <p class="t2 hint" title="Sıcaklık yükselince fan modülü tabanı %50'ye çeker.">En düşük %{floor}. Isı koruması bu ayarın önüne geçer.</p>
        {:else}
          {#each [['cpu', 'İşlemci en çok', 85], ['gpu', 'Ekran kartı en çok', 80]] as [k, name, max] (k)}
            <div class="field">
              <span class="t2">{name}</span>
              <Slider label={name} min={60} {max} value={cur.target[k]} disabled={!fanOk} format={(v) => `${v} °C`} oninput={(v) => edit({ tab: 'target', target: { ...cur.target, [k]: v } })} />
            </div>
          {/each}
          <p class="t2 hint">Fan ve işlemci hızı birlikte ayarlanır. Ağır yükte hedefin üstüne çıkabilir.{activeTab === 'target' ? ' Hedefi durdurunca önceki hız sınırları geri gelir.' : ''}</p>
        {/if}

        <div class="bar save">
          <span class="t2" role="status">
            {#if dirty}Değişiklik henüz uygulanmadı.{:else if fanMode === 'boost' && activeTab !== 'boost'}Isı koruması fanları tam hıza aldı.{:else}{STATUS[cur.tab]}{/if}
          </span>
          <div class="acts">
            {#if activeTab === 'target'}
              <button type="button" class="btn" disabled={!ctl} title={ctl ? undefined : ctlReason} onclick={() => control('temperature_target_stop', {}, { key: 'fan' })}>Hedefi durdur</button>
            {/if}
            {#if dirty}
              <button type="button" class="btn" onclick={revert}>Geri al</button>
              <button type="button" class="btn p" disabled={!fanOk || app.pending.fan || (tab === 'curve' && !!curveError)} title={fanWhy || undefined} onclick={apply}>Uygula</button>
            {/if}
          </div>
        </div>
      </section>

      <div class="stack">
        <section class="pn">
          <h2>Fanlar</h2>
          {#each fans as f (f.name)}
            <div class="fan">
              <span class="t2">{f.name}</span>
              <b>{f.duty == null ? '—' : `%${fmt(f.duty)}`}, {f.rpm == null ? '—' : fmt(f.rpm)} RPM</b>
              <div class="mb"><i style:width="{f.duty ?? 0}%"></i></div>
            </div>
          {/each}
          {#if val(s.fans.thermal_override)}
            <p class="hot">Sistem ısı koruması devrede: fanlar tam hızda.</p>
          {/if}
        </section>

        <section class="pn">
          <h2>En yüksek hız</h2>
          {#each speeds as r (r.id)}
            <div class="field lim">
              <span class="t2">{r.name}</span>
              <div title={r.disabled ? why(r.capId) || 'Hız aralığı okunamıyor' : undefined}>
                <Slider
                  label="{r.name} en yüksek hız"
                  min={r.usable ? r.min : 0}
                  max={r.end}
                  step={r.step}
                  value={r.position}
                  disabled={r.disabled}
                  format={r.text}
                  oninput={(v) => (pending[r.id] = { value: v, at: null })}
                  onchange={(v) => sendSpeed(r, v)} />
              </div>
            </div>
          {/each}
          <p class="t2 hint">Sürgünün en sağı sınırsızdır.</p>
          {#if val(s.cpu.boost) === false}
            <p class="t2 hint">Boost kapalıyken işlemci en çok 2.400 MHz dolayında çalışır.</p>
          {/if}
        </section>

        <section class="pn">
          <h2>Güç profili</h2>
          <div class="profile" title={why('power_profile') || undefined}>
            <Segmented label="Güç profili" wide options={POWER} value={power} disabled={!ctl || !cap('power_profile').ok} onchange={(profile) => control('power', { profile }, { key: 'power' })} />
          </div>
          <p class="t2 hint" title={power ? POWER_NAMES[power] : undefined}>{POWER_HINTS[power] ?? 'Güç profili okunamıyor.'}</p>
        </section>
      </div>
    </div>

    <details class="pn">
      <summary>Gelişmiş ayarlar</summary>
      <div class="two adv">
        <div>
          <div class="li big">
            <span>Enerji tercihi<small>İşlemcinin hıza mı tasarrufa mı yakın duracağı</small></span>
            <div class="c">
              <select class="sel" aria-label="Enerji tercihi" title={why('cpu_epp') || undefined} value={epp ?? ''} disabled={!ctl || !cap('cpu_epp').ok || !eppChoices.length} onchange={setEpp}>
                {#if !eppChoices.includes(epp)}<option value={epp ?? ''}>{epp ? eppName(epp) : '—'}</option>{/if}
                {#each eppChoices as e (e)}<option value={e}>{eppName(e)}</option>{/each}
              </select>
            </div>
          </div>
          <div class="li big">
            <span>Eğriyi yumuşat<small>Noktalar arasında fan daha yumuşak hızlanır</small></span>
            <div class="c">
              <Switch checked={cur.interpolation === 'monotone_cubic'} label="Eğriyi yumuşat" disabled={!fanOk} title={fanWhy || undefined} onchange={(on) => edit({ tab: 'curve', interpolation: on ? 'monotone_cubic' : 'linear' })} />
            </div>
          </div>
        </div>
        <div>
          <div class="li"><span class="t2">İşlemci iç sıcaklığı (Tctl)</span><b>{degrees(s.cpu.tctl_c)}</b></div>
          <div class="li"><span class="t2">Ekran kartının güç durumu</span><b>{pstate}</b></div>
          <div class="li"><span class="t2">Ekran kartının hızı</span><b>{fmt(val(s.gpu.clock_graphics_mhz), 0, 'MHz')}</b></div>
          <div class="li"><span class="t2">Ekran kartı belleğinin hızı</span><b>{fmt(val(s.gpu.clock_memory_mhz), 0, 'MHz')}</b></div>
          <div class="li" title="NVML'de salt okunur"><span class="t2">Ekran kartının güç sınırı</span><b>{fmt(val(s.gpu.enforced_limit_w), 0, 'W')}</b></div>
          <div class="li" title="RAPL"><span class="t2">İşlemci paket gücü</span><b>{fmt(val(s.cpu.package_w), 1, 'W')}</b></div>
          <div class="li" title="amdgpu power1_input: tümleşik grafikle birlikte tüm işlemci paketi"><span class="t2">APU paket gücü (PPT)</span><b>{fmt(val(s.cpu.apu_ppt_w), 1, 'W')}</b></div>
          <div class="li" title={cap('cpu_ppt').reason || undefined}><span class="t2">İşlemci güç sınırı</span><b>{cap('cpu_ppt').ok ? 'Ayarlanabilir' : 'Bu cihazda ayarlanamıyor'}</b></div>
        </div>
      </div>
    </details>
  {/if}
</div>

<style>
  .cool { display: grid; grid-template-columns: minmax(0, 1fr) 320px; gap: 12px; align-items: start; }
  .auto { padding: 28px 0 12px; max-width: 460px; }
  .legend { margin-top: 12px; }
  .guard { margin-left: auto; }
  .field { display: grid; grid-template-columns: minmax(0, 1fr); margin-top: 12px; }
  /* Prototipteki gibi: değer adın karşısında, sürgü tam genişlikte. */
  .field { position: relative; }
  .field :global(.slider b) { position: absolute; right: 0; top: 0; }
  .hint { font-size: 13px; margin-top: 8px; }
  .save { margin-top: 14px; padding-top: 14px; border-top: 1px solid var(--hair); min-height: 47px; }
  .acts { display: flex; gap: 8px; margin-left: auto; }
  .fan { display: grid; grid-template-columns: 1fr auto; column-gap: 8px; margin-top: 12px; }
  .fan b { font-weight: 500; }
  .hot { color: var(--hot); font-size: 13px; margin-top: 10px; }
  .profile { margin-top: 12px; }
  summary { font-size: 15px; font-weight: 600; list-style: none; display: flex; align-items: center; gap: 8px; border-radius: 6px; }
  summary::-webkit-details-marker { display: none; }
  summary::before { content: ''; width: 7px; height: 7px; border-right: 1.6px solid var(--t2); border-bottom: 1.6px solid var(--t2); transform: rotate(-45deg); margin: 0 4px 0 2px; }
  details[open] summary::before { transform: rotate(45deg); }
  .adv { column-gap: 40px; margin-top: 8px; align-items: start; }
  @media (max-width: 1060px) {
    .cool { grid-template-columns: minmax(0, 1fr); }
    .guard { margin-left: 0; }
  }
</style>

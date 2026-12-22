<script>
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { app, val, canControl, cap, session, refreshSession, toast, errorText } from '../state.svelte.js';
  import PageHead from '../ui/PageHead.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import Slider from '../ui/Slider.svelte';
  import Confirm from '../ui/Confirm.svelte';
  import { latest } from '../latest.js';
  import KeyboardView from '../keyboard/KeyboardView.svelte';
  import GridView from '../keyboard/GridView.svelte';
  import Calibrate from '../keyboard/Calibrate.svelte';
  import { CHANNELS, KEYS, GROUPS, mapping, patternFrame, thermalColor } from '../keyboard/layout.js';
  import { kb, serial, seed, dirty, effectNow, paintChannels, revert, applyFrame, chooseEffect, resendEffect, sendBrightness } from '../keyboard/store.svelte.js';

  const ctl = $derived(canControl() && cap('rgb').ok);
  const reason = $derived(
    !canControl() ? 'r9td denetimde değil (gölge modu ya da bağlantı yok)' : !cap('rgb').ok ? cap('rgb').reason || 'Klavye ışığı desteklenmiyor' : '',
  );
  const busy = $derived(kb.busy > 0);
  const map = $derived(mapping(kb.keymap));
  const effect = $derived(effectNow());
  const paintable = $derived(effect !== 'thermal' && effect !== 'audio');
  const paintReason = $derived(reason || (paintable ? '' : 'Boyamak için Sabit, Nefes ya da Dalga seç'));
  const canPaint = $derived(ctl && paintable);
  const unsent = $derived(dirty());
  const temp = $derived(val(app.snap?.cpu?.ec_temp_c));

  let calibrating = $state(false);
  let hidden = $state(document.hidden);

  // Önizleme animasyonu pencere odakta değilken ve ~20 sn girdisizken durur.
  let still = $state(false);
  let rest;
  function wake() {
    still = false;
    clearTimeout(rest);
    rest = setTimeout(() => (still = true), 20000);
  }
  function sleep() {
    clearTimeout(rest);
    still = true;
  }

  onMount(() => {
    wake();
    return () => clearTimeout(rest);
  });
  onMount(() => {
    invoke('keymap')
      .then((doc) => (kb.keymap = doc))
      .catch(() => {});
  });
  let seeded = false;
  $effect(() => {
    if (seeded || !app.connected) return;
    seeded = true;
    serial(seed);
  });

  const SWATCHES = [
    ['#a8202a', 'Koyu kırmızı'], ['#f0522c', 'Kor'], ['#ff9d57', 'Turuncu'], ['#f3e9e4', 'Beyaz'],
    ['#3f7ed0', 'Mavi'], ['#3f9e66', 'Yeşil'], ['#000000', 'Söndür'],
  ];
  const custom = $derived(!SWATCHES.some(([c]) => c === kb.color));
  function swatchKeys(e) {
    const d = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!d) return;
    const items = [...e.currentTarget.querySelectorAll('[role="radio"]')];
    const from = items.indexOf(document.activeElement);
    if (from < 0) return;
    e.preventDefault();
    const i = (from + d + items.length) % items.length;
    items[i].focus();
    kb.color = SWATCHES[i][0];
  }

  const channels = (id) => map.channels.get(id) ?? [];
  const colorOf = (id) => {
    const [i] = channels(id);
    if (i === undefined) return null;
    return effect === 'thermal' && temp != null ? thermalColor(temp) : kb.frame[i];
  };
  const unmapped = $derived(map.verified ? (id) => !map.channels.has(id) : null);
  function pick(i) {
    if (i === undefined) return;
    kb.color = kb.frame[i];
    toast('Tuşun rengi alındı.');
  }
  function paintGroup(e) {
    const g = GROUPS.find((x) => x.name === e.currentTarget.value);
    if (g) paintChannels(KEYS.filter(g.f).flatMap((k) => channels(k.id)));
    e.currentTarget.value = '';
  }
  const all = (color) => paintChannels(Array.from({ length: CHANNELS }, (_, i) => i), color);
  function pattern(name) {
    kb.frame = patternFrame(name, map);
    kb.edited = true;
  }

  const anim = $derived(
    hidden || still
      ? null
      : effect === 'breathing'
        ? { kind: 'breathing', seconds: kb.period / 1000 }
        : effect === 'wave'
          ? { kind: 'wave', seconds: 20 / kb.speed }
          : null,
  );
  const effects = $derived(
    [['static', 'Sabit'], ['breathing', 'Nefes'], ['wave', 'Dalga'], ['thermal', 'Sıcaklığa göre'], ['audio', 'Sese göre']].map(([value, label]) => ({
      value,
      label,
      disabled: value === 'audio' && !app.session,
      title: reason || (value === 'audio' && !app.session ? 'r9t-session gerekli' : ''),
    })),
  );
  const effectText = $derived(
    {
      static: 'Boyadığın renkler sabit yanar.',
      breathing: 'Boyadığın renkler yavaşça yanıp söner.',
      wave: 'Boyadığın renkler soldan sağa dalgalanır.',
      thermal: temp == null ? 'İşlemci sıcaklığı okunamıyor.' : `İşlemci ${Math.round(temp)} °C. Isındıkça koyu kırmızıdan turuncuya, sonra beyaza döner.`,
      audio: 'Çalan sese göre yanar.',
    }[effect] ?? 'Boyayıp klavyeye uygula.',
  );

  // Boşta ışık süresi r9t-session'dadır (politika belgesindeki alanı okuyan yok).
  const idle = $derived(app.session?.idle_timeout_s ?? null);
  const idleText = (s) => (s === 0 ? 'Asla' : s % 60 ? `${s} sn` : `${s / 60} dk`);
  const idleOptions = $derived([0, 30, 120, ...(idle != null && ![0, 30, 120].includes(idle) ? [idle] : [])].map((value) => ({ value, label: idleText(value) })));
  let savingIdle = $state(false);
  async function setIdle(seconds) {
    if (seconds === idle || savingIdle) return;
    savingIdle = true;
    try {
      await session('set_idle_timeout', { seconds });
      await refreshSession();
    } catch {
      /* bildirim gösterildi */
    } finally {
      savingIdle = false;
    }
  }

  const assigned = $derived(kb.keymap?.calibrated_count ?? 0);
  async function resetMap() {
    try {
      kb.keymap = await invoke('reset_keymap');
      kb.draft = null;
      toast('Tuş eşleştirmesi silindi.');
    } catch (e) {
      toast(errorText(e), 'bad', 7000);
    }
  }
</script>

<svelte:document onvisibilitychange={() => (hidden = document.hidden)} />
<svelte:window onblur={sleep} onfocus={wake} onpointermove={wake} onpointerdown={wake} onkeydown={wake} onwheel={wake} oninput={wake} />

<div class="pg">
  <PageHead title="Klavye" sub="Rengi seç, sürükleyerek boya. Sağ tık tuşun rengini alır." />

  {#if calibrating}
    <Calibrate disabled={!ctl} {reason} onclose={() => (calibrating = false)} />
  {:else}
    <section class="pn">
      <div class="bar">
        <div class="tools">
          <!-- svelte-ignore a11y_interactive_supports_focus -->
          <div class="sws" role="radiogroup" aria-label="Renk" onkeydown={swatchKeys}>
            {#each SWATCHES as [c, name], i (c)}
              <button
                type="button"
                role="radio"
                class="swatch"
                style:background={c}
                aria-label={name}
                title={reason || undefined}
                aria-checked={kb.color === c}
                tabindex={kb.color === c || (custom && i === 0) ? 0 : -1}
                disabled={!ctl}
                onclick={() => (kb.color = c)}></button>
            {/each}
          </div>
          <span class="custom" class:sel-on={custom} style:background={custom ? kb.color : null} title={reason || undefined}>
            <input type="color" bind:value={kb.color} disabled={!ctl} aria-label="Kendi rengin" />
          </span>
        </div>
        <div class="tools">
          <Segmented
            label="Görünüm"
            options={[{ value: 'keys', label: 'Klavye' }, { value: 'grid', label: 'Izgara' }]}
            value={kb.view}
            onchange={(v) => (kb.view = v)} />
          {#if kb.view === 'keys'}
            <select class="sel" aria-label="Tuş grubunu boya" disabled={!canPaint} title={paintReason || undefined} onchange={paintGroup}>
              <option value="">Grup boya</option>
              {#each GROUPS as g (g.name)}<option value={g.name}>{g.name}</option>{/each}
            </select>
          {/if}
          <button type="button" class="btn" disabled={!canPaint} title={paintReason || undefined} onclick={() => all(kb.color)}>Tümünü boya</button>
          <button type="button" class="btn" disabled={!canPaint} title={paintReason || undefined} onclick={() => all('#000000')}>Işığı kapat</button>
        </div>
      </div>

      {#if !map.verified}
        <div class="bar notice">
          <span class="note">Tuş eşleştirme yapılmadı; boyarken yan tuşun ışığı yanabilir.</span>
          <button type="button" class="btn s" disabled={!ctl || busy} title={reason || undefined} onclick={() => (calibrating = true)}>Eşleştirmeyi başlat</button>
        </div>
      {/if}

      {#if kb.view === 'keys'}
        <KeyboardView
          {colorOf}
          {unmapped}
          {anim}
          brightness={kb.brightness}
          disabled={!ctl}
          {reason}
          onpaint={(id) => canPaint && paintChannels(channels(id))}
          onpick={(id) => pick(channels(id)[0])} />
        {#if map.verified && KEYS.some((k) => !map.channels.has(k.id))}
          <p class="note">Soluk tuşların ışığı eşleştirilmedi.</p>
        {/if}
      {:else}
        <GridView colors={kb.frame} {map} disabled={!canPaint} reason={paintReason} onpaint={(list) => paintChannels(list)} onpick={pick} />
      {/if}

      <div class="bar send">
        <span class="note" role="status">{reason || (unsent ? 'Uygulanmamış değişiklik var.' : effectText)}</span>
        <div class="tools">
          {#if unsent && kb.applied}<button type="button" class="btn g" disabled={busy} onclick={revert}>Geri al</button>{/if}
          <button type="button" class="btn p" disabled={!canPaint || !unsent || busy} title={paintReason || (unsent ? undefined : 'Gönderilecek değişiklik yok')} onclick={applyFrame}>Klavyeye uygula</button>
        </div>
      </div>

      <div class="bar">
        <Segmented label="Efekt" options={effects} value={effect} disabled={!ctl} onchange={(kind) => latest('effect', kind, chooseEffect)} />
        <div class="sliders">
          {#if effect === 'breathing'}
            <div class="sl" title={reason || undefined}>
              <span>Nefes süresi</span>
              <Slider bind:value={kb.period} min={1000} max={8000} step={250} label="Nefes süresi" disabled={!ctl} format={(v) => `${(v / 1000).toLocaleString('tr-TR')} sn`} onchange={() => resendEffect('breathing')} />
            </div>
          {:else if effect === 'wave'}
            <div class="sl" title={reason || undefined}>
              <span>Hız</span>
              <Slider bind:value={kb.speed} min={1} max={10} label="Dalga hızı" disabled={!ctl} onchange={() => resendEffect('wave')} />
            </div>
          {/if}
          <div class="sl" title={reason || undefined}>
            <span>Parlaklık</span>
            <Slider bind:value={kb.brightness} min={0} max={100} label="Parlaklık" disabled={!ctl} format={(v) => `%${v}`} onchange={sendBrightness} />
          </div>
        </div>
      </div>
      <p class="note foot">{unsent && !reason ? `${effectText} ` : ''}Efektler pilde, boşta ve kapak kapalıyken durur.</p>
    </section>

    <div class="two">
      <section class="pn">
        <h2>Hazır desenler</h2>
        <div class="pat">
          {#each [['kizil', 'Kızıl dalga'], ['kor', 'Kor'], ['beyaz', 'Sade beyaz']] as [id, name] (id)}
            <button type="button" disabled={!canPaint} title={paintReason || undefined} onclick={() => pattern(id)}><i class={id}></i>{name}</button>
          {/each}
        </div>
      </section>
      <section class="pn">
        <h2>Davranış</h2>
        <div class="li big">
          <span>Boşta ışığı kapat<small>Tuşa basınca geri açılır</small></span>
          <div class="c">
            {#if app.session}
              <Segmented label="Boşta ışığı kapat" options={idleOptions} value={idle} disabled={savingIdle} onchange={setIdle} />
            {:else}
              <span class="note" title="r9t-session çalışmıyor">r9t-session gerekli</span>
              <Segmented label="Boşta ışığı kapat" options={idleOptions.map((o) => ({ ...o, title: 'r9t-session çalışmıyor' }))} disabled />
            {/if}
          </div>
        </div>
        <div class="li big">
          <span>Tuş eşleştirme<small>{map.verified ? `${assigned} tuş eşleşti` : kb.draft ? 'Yarım kaldı' : 'Yapılmadı'}</small></span>
          <div class="c">
            <button type="button" class="btn s" disabled={!ctl || busy} title={reason || undefined} onclick={() => (calibrating = true)}>
              {kb.draft ? 'Sürdür' : map.verified ? 'Yeniden eşleştir' : 'Başlat'}
            </button>
            {#if assigned > 0}
              <Confirm label="Eşleştirmeyi sil" confirmLabel="Silinsin" disabled={!ctl || busy} title={reason} onconfirm={resetMap} />
            {/if}
          </div>
        </div>
      </section>
    </div>
  {/if}
</div>

<style>
  .tools { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .sws { display: flex; gap: 8px; }
  .swatch, .custom { width: 26px; height: 26px; border-radius: 50%; box-shadow: inset 0 0 0 1px var(--edge); flex: none; }
  .swatch[aria-checked='true'], .custom.sel-on, .custom:focus-within { outline: 2px solid var(--t1); outline-offset: 2px; }
  .swatch:disabled, .custom:has(input:disabled) { opacity: 0.45; }
  .custom { background: conic-gradient(#f0522c, #e3b341, #3f9e66, #3f7ed0, #9a5fd0, #f0522c); }
  .custom input { display: block; width: 100%; height: 100%; opacity: 0; }
  .notice { margin-top: 12px; padding: 8px 12px; border-radius: 8px; background: var(--wash); }
  .send { min-height: 32px; margin-bottom: 12px; }
  .sliders { display: flex; flex-wrap: wrap; gap: 8px 28px; justify-content: flex-end; flex: 1; }
  .sl { display: flex; align-items: center; gap: 12px; width: 280px; color: var(--t2); }
  .sl > :global(.slider) { flex: 1; color: var(--t1); }
  .foot { margin-top: 8px; }
  .pat { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 10px; margin-top: 10px; }
  .pat button { display: grid; gap: 8px; text-align: left; font-weight: 500; }
  .pat button:disabled { opacity: 0.45; }
  .pat i { display: block; height: 44px; border-radius: 8px; }
  .pat button:hover:not(:disabled) i { filter: brightness(1.2); }
  .pat .kizil { background: linear-gradient(100deg, #c82426, #4a080e 34%, #c82426 66%, #4a080e); }
  .pat .kor { background: linear-gradient(#6e0e12, #ff9646); }
  .pat .beyaz { background: #f3e9e4; }
</style>

<script>
  import { app, session, refreshSession, toast } from '../state.svelte.js';
  import { prefs } from '../prefs.svelte.js';
  import GpuMemory from '../GpuMemory.svelte';
  import PageHead from '../ui/PageHead.svelte';
  import Panel from '../ui/Panel.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import Slider from '../ui/Slider.svelte';
  import Switch from '../ui/Switch.svelte';
  import { latest } from '../latest.js';

  const LOOKS = [
    { value: 0, label: 'Gerçekçi' },
    { value: 1, label: 'Çizgi' },
    { value: 2, label: 'Gravür' },
  ];

  const sess = $derived(app.session);
  const outputs = $derived(sess?.outputs ?? []);
  const rates = (o) => [...new Set((o.available_hz ?? []).map((hz) => Math.round(hz)))].map((hz) => ({ value: hz, label: `${hz} Hz` }));

  async function setHz(o, hz) {
    try {
      const r = await session('set_refresh_rate', { output: o.name, hz });
      toast(r.message || `${o.name} ${hz} Hz`);
      await refreshSession();
    } catch {
      /* bildirim gösterildi */
    }
  }

  // Sürüklerken seçilen değer; bırakınca gönderilir, sonra gerçek değer gösterilir.
  let bright = $state(null);
  const setBright = (percent) => latest('brightness', percent, sendBright);
  async function sendBright(percent) {
    try {
      const r = await session('set_brightness', { percent });
      toast(`Ekran parlaklığı %${r.brightness_pct}`);
      await refreshSession();
    } catch {
      /* bildirim gösterildi */
    }
    if (bright === percent) bright = null;
  }

  // Etiketteki hız: dahili ekranın (yoksa tüm çıkışların) en düşük Hz'i.
  const lowHz = $derived.by(() => {
    const own = outputs.filter((o) => o.name.startsWith('eDP'));
    const all = (own.length ? own : outputs).flatMap((o) => o.available_hz ?? []);
    return all.length ? Math.round(Math.min(...all)) : 60;
  });
  // Pilde düşük Hz r9t-session'ın ayarıdır (politika belgesinin değil).
  const low = $derived(typeof sess?.low_hz_on_battery === 'boolean' ? sess.low_hz_on_battery : null);
  const watched = $derived(!!sess?.hz_policy?.includes('power-watch'));
  const lowTitle = $derived(!sess ? 'r9t-session çalışmıyor' : low == null ? 'r9t-session bu ayarı bildirmiyor; güncel sürümü gerekli' : '');
  let saving = $state(false);
  async function setLow(enabled) {
    saving = true;
    try {
      const r = await session('set_low_hz', { enabled });
      if (r?.message) toast(r.message);
      await refreshSession();
    } catch {
      /* bildirim gösterildi */
    }
    saving = false;
  }
</script>

<div class="pg">
  <PageHead title="Ekran" sub="Yenileme hızı, parlaklık ve ekran kartı belleği." />

  <div class="two top">
    <div class="stack">
      <Panel title="Görüntü">
        {#if !sess}
          <p class="t2 off">r9t-session çalışmıyor; yenileme hızı ve parlaklık oturum ajanı üzerinden değişir (<code>systemctl --user start r9t-session</code>).</p>
        {/if}
        {#each outputs as o (o.name)}
          <div class="li big">
            <span>Yenileme hızı<small>{outputs.length > 1 ? `${o.name}, ` : ''}{o.width}×{o.height}</small></span>
            <div class="c">
              <Segmented label="Yenileme hızı, {o.name}" options={rates(o)} value={Math.round(o.refresh_hz)} onchange={(hz) => setHz(o, hz)} />
            </div>
          </div>
        {/each}
        <div class="li big">
          <span>Parlaklık</span>
          <div class="c wide" title={sess && sess.brightness_pct == null ? 'Ekran parlaklığı okunamadı' : undefined}>
            <Slider
              label="Parlaklık"
              min={5}
              max={100}
              value={bright ?? sess?.brightness_pct ?? null}
              disabled={sess?.brightness_pct == null}
              format={(v) => (v == null ? '—' : `%${v}`)}
              oninput={(v) => (bright = v)}
              onchange={setBright} />
          </div>
        </div>
        <div class="li big">
          <span>Pilde {lowHz} Hz'e düş<small>{watched ? "Hz'i şu an sistemindeki power-watch betiği yönetiyor" : 'Fişe takınca eski hızına döner'}</small></span>
          <div class="c">
            <Switch checked={low === true} label="Pilde {lowHz} Hz'e düş" disabled={low == null || saving} title={lowTitle} onchange={setLow} />
          </div>
        </div>
      </Panel>

      <Panel title="Ana ekrandaki göz">
        <div class="li big">
          <span>Görünüm</span>
          <div class="c"><Segmented label="Göz görünümü" options={LOOKS} value={prefs.look} onchange={(v) => (prefs.look = v)} /></div>
        </div>
        <div class="li big">
          <span>Göster<small>Kapatınca ana ekran tamamen sade kalır</small></span>
          <div class="c"><Switch checked={prefs.eye} label="Gözü ana ekranda göster" onchange={(v) => (prefs.eye = v)} /></div>
        </div>
        <div class="li big">
          <span>Fareyi izlesin</span>
          <div class="c"><Switch checked={prefs.follow} label="Göz fareyi izlesin" disabled={!prefs.eye} onchange={(v) => (prefs.follow = v)} /></div>
        </div>
        <div class="li big">
          <span>Işık</span>
          <div class="c wide">
            <Slider label="Göz ışığı" min={40} max={130} value={prefs.light} disabled={!prefs.eye} format={(v) => `%${v}`} oninput={(v) => (prefs.light = v)} />
          </div>
        </div>
      </Panel>
    </div>

    <GpuMemory />
  </div>
</div>

<style>
  .top { align-items: start; }
  .li .c.wide { flex: 0 1 260px; min-width: 0; }
  .c.wide > :global(.slider) { flex: 1; }
  .off { font-size: 13px; padding: 8px 0; }
  code { overflow-wrap: anywhere; }
</style>

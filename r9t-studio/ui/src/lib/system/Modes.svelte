<script>
  import { invoke } from '@tauri-apps/api/core';
  import { app, val, fmt, canControl, control, toast } from '../state.svelte.js';
  import { bench, METRICS, startRun, stopRun } from '../bench.svelte.js';
  import Panel from '../ui/Panel.svelte';
  import Row from '../ui/Row.svelte';
  import Confirm from '../ui/Confirm.svelte';
  import { CTL_REASON, COPY_SUFFIX, ROWS, clone, copyOf, profileLabel, summary, latestDoc, saveDoc } from './common.js';

  const ctl = $derived(canControl());
  const doc = $derived(app.policy?.document);
  const names = $derived(doc ? Object.keys(doc.profiles) : []);
  const why = $derived(ctl ? '' : CTL_REASON);

  async function remove(name) {
    const next = await latestDoc();
    if (!next?.profiles[name]) return;
    delete next.profiles[name];
    for (const k of ['startup', 'ac', 'battery']) if (next.automation[k] === name) next.automation[k] = null;
    next.automation.apps = next.automation.apps.filter((r) => r.profile !== name);
    await saveDoc(next, `"${name}" silindi (ona bağlı kurallar da kaldırıldı).`);
  }

  // ---------- Şu anki ayarlardan mod: okunabilen değerler anlık görüntüden, gerisi son uygulanandan ----------
  let newName = $state('');
  const reserved = $derived(newName.trim().endsWith(COPY_SUFFIX.trim()));
  const canSave = $derived(ctl && !!doc && !!newName.trim() && !reserved);
  async function saveCurrent() {
    const n = newName.trim();
    if (!canSave) return;
    const next = await latestDoc();
    if (!next) return;
    const s = app.snap, last = app.policy?.last ?? {};
    // İstenen değer (0 = sınırsız) yazılır; canlı okuma yalnız hiç istenmemişse.
    // r9td rengi ve parlaklığı ancak birlikte kabul eder.
    const colours = last.rgb_map ? { rgb_map: last.rgb_map } : last.rgb ? { rgb: last.rgb } : null;
    next.profiles[n] = clone({
      power_profile: last.power_profile ?? val(s?.power?.profile) ?? undefined,
      boost_enabled: last.boost_enabled ?? val(s?.cpu?.boost) ?? undefined,
      cpu_max_mhz: last.cpu_max_mhz ?? val(s?.cpu?.max_freq_mhz) ?? undefined,
      cpu_epp: last.cpu_epp ?? val(s?.cpu?.epp) ?? undefined,
      gpu_max_mhz: last.gpu_max_mhz ?? val(s?.gpu?.locked_clock_mhz) ?? undefined,
      fan: last.fan ?? { mode: 'auto' },
      ...(colours && last.brightness != null ? { ...colours, brightness: last.brightness } : {}),
    });
    if (await saveDoc(next, `"${n}" kaydedildi.`)) newName = '';
  }

  // ---------- JSON içe/dışa aktarma ----------
  let picker = $state(null);
  async function exportDoc() {
    try {
      const path = await invoke('export_file', { name: 'r9t-profiller.json', content: JSON.stringify(doc, null, 2) });
      toast(`Dışa aktarıldı: ${path}`);
    } catch (e) {
      toast(String(e), 'bad');
    }
  }
  async function importFile(e) {
    const file = e.currentTarget.files?.[0];
    e.currentTarget.value = '';
    if (!file || !doc) return;
    let data;
    try {
      data = JSON.parse(await file.text());
    } catch {
      toast('Dosya JSON değil.', 'bad');
      return;
    }
    const incoming = data?.profiles && typeof data.profiles === 'object' ? data.profiles : null;
    if (!incoming || Array.isArray(incoming)) {
      toast('Dosyada "profiles" nesnesi yok (r9t-profiller.json biçimi bekleniyor).', 'bad');
      return;
    }
    const next = await latestDoc();
    if (!next) return;
    const added = [];
    for (const [n, p] of Object.entries(incoming)) {
      let name = n;
      for (let i = 2; next.profiles[name]; i++) name = `${n} (${i})`;
      next.profiles[name] = p;
      added.push(name);
    }
    // r9td belgeyi bütünüyle doğrular; geçersiz mod varsa hiçbir şey yazılmaz.
    await saveDoc(next, `${added.length} mod içe aktarıldı: ${added.join(', ')}`);
  }

  // ---------- Kararlılık testi ve iki mod kıyası (durum bench.svelte.js içinde) ----------
  const SHOWN = {
    cpu_c: 'İşlemci sıcaklığı',
    gpu_c: 'Ekran kartı sıcaklığı',
    cpu_w: 'İşlemci gücü',
    gpu_w: 'Ekran kartı gücü',
    cpu_mhz: 'İşlemci hızı',
    cpu_rpm: 'İşlemci fanı',
    gpu_rpm: 'Ekran kartı fanı',
  };
  const diff = (a, b) => (a == null || b == null ? null : b - a);
  const A = $derived(bench.results.A);
  const B = $derived(bench.results.B);
  const warnings = $derived.by(() => {
    if (!A || !B) return [];
    const w = ['İş yükü kontrol edilmez ve FPS ölçülmez; sonuçlar yalnız bilgi amaçlıdır.'];
    if (Math.max(A.samples, B.samples) / Math.max(1, Math.min(A.samples, B.samples)) > 1.5) w.push(`A (${A.samples}) ve B (${B.samples}) örnek sayıları çok farklı.`);
    if (!A.stable || !B.stable) w.push('Pencerelerden en az biri kararlı değil; farklar yanıltıcı olabilir.');
    return w;
  });
  const digits = (unit) => (unit === '°C' || unit === 'W' ? 1 : 0);
  const delta = (d, unit) => (d == null ? '—' : `${d > 0 ? '+' : ''}${fmt(d, digits(unit), unit)}`);

  async function exportCsv() {
    const lines = [['metrik', 'birim', 'A_ort', 'B_ort', 'fark_ort', 'A_tepe', 'B_tepe', 'fark_tepe'].join(',')];
    const f = (v) => (v == null ? '' : v.toFixed(2));
    for (const [k, t, u] of METRICS) {
      const a = A.metrics[k], b = B.metrics[k];
      lines.push([t, u, f(a.avg), f(b.avg), f(diff(a.avg, b.avg)), f(a.peak), f(b.peak), f(diff(a.peak, b.peak))].join(','));
    }
    lines.push('', `A,${A.profile},${A.samples} örnek`, `B,${B.profile},${B.samples} örnek`, '', `not,"${warnings[0] ?? ''}"`);
    try {
      toast(`CSV: ${await invoke('export_file', { name: 'r9t-kiyas.csv', content: lines.join('\n') })}`);
    } catch (e) {
      toast(String(e), 'bad');
    }
  }
</script>

<div class="cols2">
  <div class="stack">
    <Panel title="Kayıtlı modlar">
      {#snippet actions()}
        <span class="io">
          <button type="button" class="btn s g" disabled={!ctl || !doc} title={why} onclick={() => picker.click()}>İçe aktar</button>
          <button type="button" class="btn s g" disabled={!doc} onclick={exportDoc}>Dışa aktar</button>
          <input type="file" accept=".json,application/json" hidden aria-label="İçe aktarılacak dosya" bind:this={picker} onchange={importFile} />
        </span>
      {/snippet}
      {#if !doc}
        <p class="note">Kayıtlı modlar okunamadı.</p>
      {:else if !names.length}
        <p class="note empty">Henüz kayıtlı mod yok. Aşağıdan şu anki ayarlara bir ad ver.</p>
      {/if}
      {#each names as n (n)}
        {@const p = doc.profiles[n]}
        {@const active = app.snap?.authority?.active_profile === n}
        <Row label={n} hint="{active ? 'Etkin. ' : ''}{copyOf(n, p) ? 'Hazır mod. ' : ''}{summary(p)}">
            <button type="button" class="btn s" aria-label="{n} modunu uygula" disabled={!ctl} title={why} onclick={() => control('apply_profile', { name: n }, { key: 'apply' })}>Uygula</button>
            <Confirm label="Sil" confirmLabel="Evet, sil" disabled={!ctl} title={ctl ? `${n} modunu sil` : CTL_REASON} onconfirm={() => remove(n)} />
        </Row>
      {/each}
      {#if names.length}
        <details>
          <summary>Değerleri yan yana göster</summary>
          <div class="wide">
            <table class="tb">
              <thead><tr><th>Ayar</th>{#each names as n (n)}<th>{n}</th>{/each}</tr></thead>
              <tbody>
                {#each ROWS as [t, f] (t)}
                  <tr>
                    <td>{t}</td>
                    {#each names as n (n)}
                      <td>
                        {#if t === 'Klavye' && doc.profiles[n].rgb}<i class="swatch" style:background="rgb({doc.profiles[n].rgb.join(',')})"></i>{/if}
                        {f(doc.profiles[n])}
                      </td>
                    {/each}
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        </details>
      {/if}
      <form class="add" onsubmit={(e) => { e.preventDefault(); saveCurrent(); }}>
        <input class="inp" placeholder="Şu anki ayarlara bir ad ver" aria-label="Mod adı" maxlength="48" bind:value={newName} />
        <button
          type="submit"
          class="btn"
          disabled={!canSave}
          title={why || (reserved ? '"(hazır)" ile biten adlar hazır modlara ayrılmıştır' : undefined)}>Modu kaydet</button>
      </form>
      <p class="note">{reserved ? '"(hazır)" ile biten adlar hazır modlara ayrılmıştır.' : 'En son istediğin güç, işlemci, ekran kartı, fan ve klavye ayarları kaydedilir.'}</p>
    </Panel>

    <Panel title="Kararlılık testi">
      <p class="t2 lead">60 saniye boyunca sıcaklığı, gücü, hızı ve fanı ölçer. Ölçerken oyunun ya da işin açık olsun.</p>
      {#if bench.run}
        <div class="run">
          <span role="status">{bench.run.left} sn kaldı, {bench.run.rows} örnek</span>
          <button type="button" class="btn" onclick={stopRun}>İptal</button>
        </div>
      {:else}
        <button type="button" class="btn p" disabled={!app.connected} title={app.connected ? undefined : 'r9td bağlı değil'} onclick={startRun}>Testi başlat</button>
      {/if}
      {#if bench.lastRun}
        {@const r = bench.lastRun}
        <div class="last">
          <Row label="Son ölçüm" hint="{profileLabel(r.profile)}, {r.at}, {r.samples} örnek"><b>{r.stable ? 'Kararlı' : 'Kararsız'}</b></Row>
          {#each r.notes as n (n)}<p class="note">{n}</p>{/each}
          <div class="run">
            <button type="button" class="btn s" onclick={() => (bench.results.A = { ...r, label: 'A' })}>A olarak sakla</button>
            <button type="button" class="btn s" onclick={() => (bench.results.B = { ...r, label: 'B' })}>B olarak sakla</button>
          </div>
        </div>
      {/if}
    </Panel>
  </div>

  <Panel title="İki modu karşılaştır">
    {#snippet actions()}
      {#if A || B}
        <span class="io">
          <button type="button" class="btn s g" disabled={!A || !B} title={A && B ? '' : 'Önce A ve B ölçümünü sakla'} onclick={exportCsv}>CSV olarak aktar</button>
          <button type="button" class="btn s g" onclick={() => (bench.results = { A: null, B: null })}>Temizle</button>
        </span>
      {/if}
    {/snippet}
    {#if !A && !B}
      <p class="note empty">Henüz karşılaştırılacak ölçüm yok. Bir testi bitirip sonucu A olarak, başka bir modla yaptığın testi B olarak sakla.</p>
    {:else}
      {#each [['avg', 'Ortalama'], ['peak', 'En yüksek']] as [field, title] (field)}
        <table class="tb">
          <thead>
            <tr>
              <th>{title}</th>
              <th>{A ? profileLabel(A.profile) : 'A'}</th>
              <th>{B ? profileLabel(B.profile) : 'B'}</th>
              <th>Fark</th>
            </tr>
          </thead>
          <tbody>
            {#each METRICS as [k, , u] (k)}
              {@const a = A?.metrics[k][field]}
              {@const b = B?.metrics[k][field]}
              <tr>
                <td>{SHOWN[k]}</td>
                <td>{fmt(a, digits(u), u)}</td>
                <td>{fmt(b, digits(u), u)}</td>
                <td><b>{delta(diff(a, b), u)}</b></td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/each}
      {#each warnings as w (w)}<p class="note">{w}</p>{/each}
    {/if}
  </Panel>
</div>

<style>
  .io { display: flex; gap: 4px; }
  .empty { margin: 8px 0; }
  .lead { margin: 4px 0 14px; }
  .add, .run { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .add { margin-top: 14px; }
  .run { margin-top: 8px; }
  .last { margin-top: 14px; border-top: 1px solid var(--hair); }
  .cols2 :global(.li > span:first-child) { overflow-wrap: anywhere; }
  details { border-top: 1px solid var(--hair); padding-top: 8px; margin-top: 6px; }
  summary { color: var(--t2); font-size: 13px; }
  .wide { overflow-x: auto; }
  .wide th, .wide td { padding-left: 12px; white-space: nowrap; }
  .wide th:first-child, .wide td:first-child { padding-left: 0; }
  .swatch { display: inline-block; width: 10px; height: 10px; border-radius: 3px; margin-right: 4px; }
  .tb + .tb { margin-top: 20px; }
  p.note { margin-top: 10px; }
</style>

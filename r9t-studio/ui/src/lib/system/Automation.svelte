<script>
  import { app, canControl, control, session, read, every, refreshPolicy, toast } from '../state.svelte.js';
  import { modes } from '../modes.js';
  import Panel from '../ui/Panel.svelte';
  import Row from '../ui/Row.svelte';
  import { CTL_REASON, SESSION_REASON, copyOf, latestDoc, saveDoc, rememberCopies } from './common.js';
  import { draft, discard, merge, dirty, rules, setRule, slotToken, setSlot } from './draft.svelte.js';

  const ctl = $derived(canControl());
  const doc = $derived(app.policy?.document);
  const why = $derived(ctl ? '' : CTL_REASON);
  const paused = $derived(app.policy?.paused);
  const builtin = $derived(modes(app.caps));
  const own = $derived(doc ? Object.keys(doc.profiles).filter((n) => !copyOf(n, doc.profiles[n])) : []);
  const changed = $derived(dirty(doc));
  const list = $derived(doc ? rules(doc) : []);

  // Duraklatma başka yerden de gelebilir; görünürken tazelenir.
  $effect(() => every(10000, refreshPolicy));

  let pausedAt = $state(null);
  $effect(() => {
    pausedAt = null;
    if (!paused) return;
    read('events', { limit: 100 })
      .then((r) => {
        const t = Math.max(0, ...(r.events ?? []).filter((e) => e.method === 'automation_pause' && e.ok).map((e) => e.time_ms));
        pausedAt = t ? new Date(t).toLocaleString('tr-TR', { dateStyle: 'short', timeStyle: 'short' }) : null;
      })
      .catch(() => {});
  });

  async function save() {
    const latest = await latestDoc();
    if (!latest) return;
    let next;
    try {
      next = merge(latest);
    } catch (e) {
      toast(e.message, 'bad', 7000);
      return;
    }
    if (await saveDoc(next, 'Otomasyon kuralları kaydedildi.')) {
      rememberCopies(next);
      discard();
    }
  }

  // ---------- Kurallar ----------
  let adding = $state(false);
  let exe = $state('');
  let choice = $state('');
  const full = $derived(list.length >= 32);
  const validExe = (e) => e.startsWith('/') || (e.startsWith('class:') && e.length > 6);

  function addRule(executable, value) {
    if (list.some((r) => r.executable === executable)) {
      toast('Bu kural zaten var.', 'warn');
      return false;
    }
    setRule(doc, executable, value);
    return true;
  }
  function submit(e) {
    e.preventDefault();
    const name = exe.trim();
    if (!validExe(name)) {
      toast('Tam yol (/ ile başlar) ya da class: ile başlayan pencere adı yazın.', 'warn');
      return;
    }
    if (choice && addRule(name, choice)) {
      exe = '';
      choice = '';
      adding = false;
    }
  }

  // ---------- Steam ----------
  let steam = $state(null);
  let loading = $state(false);
  async function loadSteam() {
    loading = true;
    try {
      steam = (await session('steam_games')).games;
    } catch {
      steam = null;
    }
    loading = false;
  }

  function ruleName(executable) {
    if (executable === 'class:steam_app_*') return 'Bütün Steam oyunları';
    const id = executable.match(/^class:steam_app_(\d+)$/)?.[1];
    if (id) return steam?.find((g) => String(g.appid) === id)?.name ?? `Steam oyunu ${id}`;
    if (executable.startsWith('class:')) return executable.slice(6);
    return executable.split('/').filter(Boolean).pop() ?? executable;
  }
</script>

{#snippet options(value, battery = false)}
  <optgroup label="Hazır modlar">
    {#each builtin as m (m.key)}
      {#if !(battery && m.key === 'turbo') || value === 'm:turbo'}
        <option value="m:{m.key}" disabled={battery && m.key === 'turbo'}>{m.name}</option>
      {/if}
    {/each}
  </optgroup>
  {#if own.length}
    <optgroup label="Modlarım">
      {#each own as n (n)}<option value="p:{n}">{n}</option>{/each}
    </optgroup>
  {/if}
{/snippet}

{#if changed}
  <section class="pn save" aria-label="Kaydedilmemiş değişiklik">
    <span>Kaydedilmemiş değişiklik var.</span>
    <div>
      <button type="button" class="btn g" onclick={discard}>Değişiklikleri at</button>
      <button type="button" class="btn p" disabled={!ctl || !!app.pending.configure} title={why} onclick={save}>Kaydet</button>
    </div>
  </section>
{/if}

<div class="cols2">
  <div class="stack">
    <Panel title="Priz ve pil">
      <Row
        label={paused == null ? 'Otomasyon durumu okunamadı' : paused ? 'Otomasyon duraklatıldı' : 'Otomasyon çalışıyor'}
        hint={paused
          ? `${pausedAt ? `${pausedAt} tarihinde durduruldu. ` : ''}Sürdürünceye kadar mod kendiliğinden değişmez`
          : 'Modu priz, pil ve uygulamalar seçer'}>
        {#if paused}
          <button type="button" class="btn s" disabled={!ctl} title={why} onclick={() => control('automation_resume')}>Sürdür</button>
        {:else}
          <button type="button" class="btn s" disabled={!ctl || paused == null} title={why} onclick={() => control('automation_pause')}>Duraklat</button>
        {/if}
      </Row>
      {#if !doc}
        <p class="note">Kurallar okunamadı.</p>
      {:else}
        {#each [['startup', 'Açılışta'], ['ac', 'Prize takınca'], ['battery', 'Pile geçince']] as [k, t] (k)}
          {@const value = slotToken(doc, k)}
          <Row label={t} big>
            <select class="sel" aria-label={t} data-slot={k} disabled={!ctl} title={why} {value} onchange={(e) => setSlot(doc, k, e.currentTarget.value)}>
              <option value="">Değiştirme</option>
              {@render options(value, k === 'battery')}
            </select>
          </Row>
        {/each}
      {/if}
    </Panel>

    <Panel title="Steam oyunları">
      <p class="t2 lead">Kurulu oyunlarını listeleyip her birine mod seçebilirsin.</p>
      <button type="button" class="btn" disabled={!app.session || loading} title={app.session ? '' : SESSION_REASON} onclick={loadSteam}>{loading ? 'Okunuyor…' : 'Oyunları listele'}</button>
      {#if steam}
        <div class="games">
          {#each steam as g (g.appid)}
            {@const rule = `class:${g.class}`}
            <Row label={g.name}>
                {#if list.some((r) => r.executable === rule)}
                  <span class="t3" title={g.dir ?? ''}>Kuralı var</span>
                {:else}
                  <select class="sel" aria-label="{g.name} için mod" value="" disabled={!ctl || !doc || full} title={why || (full ? 'En fazla 32 kural' : undefined)} onchange={(e) => e.currentTarget.value && addRule(rule, e.currentTarget.value)}>
                    <option value="">Mod seç</option>
                    {@render options('')}
                  </select>
                {/if}
            </Row>
          {:else}
            <p class="note">Kurulu Steam oyunu bulunamadı.</p>
          {/each}
        </div>
      {/if}
    </Panel>
  </div>

  <Panel title="Uygulama kuralları">
    {#each list as r (r.executable)}
      <Row label="{ruleName(r.executable)} açılınca" hint={r.executable.startsWith('/') ? r.executable : r.executable.slice(6)}>
          <select class="sel" aria-label="{ruleName(r.executable)} açılınca" disabled={!ctl} title={why} value={r.value} onchange={(e) => setRule(doc, r.executable, e.currentTarget.value)}>
            {@render options(r.value)}
          </select>
          <button type="button" class="btn s g" aria-label="{ruleName(r.executable)} kuralını sil" disabled={!ctl} title={why} onclick={() => setRule(doc, r.executable, null)}>Sil</button>
      </Row>
    {:else}
      <p class="note empty">{doc ? 'Henüz uygulama kuralı yok. Uygulama kapanınca önceki ayarlar geri gelir.' : 'Kurallar okunamadı.'}</p>
    {/each}
    {#if adding}
      <form onsubmit={submit}>
        <input class="inp" aria-label="Uygulama yolu ya da pencere adı" placeholder="/usr/bin/oyun ya da class:steam_app_*" bind:value={exe} />
        <select class="sel" aria-label="Yeni kural modu" bind:value={choice}>
          <option value="">Mod seç</option>
          {@render options('')}
        </select>
        <button type="submit" class="btn" disabled={!exe.trim() || !choice}>Ekle</button>
        <button type="button" class="btn g" onclick={() => (adding = false)}>Vazgeç</button>
      </form>
    {:else}
      <button type="button" class="btn open" disabled={!ctl || !doc || full} title={why || (full ? 'En fazla 32 kural' : '')} onclick={() => (adding = true)}>Kural ekle</button>
    {/if}
  </Panel>
</div>

<style>
  .save { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; padding-top: 10px; padding-bottom: 10px; box-shadow: inset 0 0 0 1px var(--sand); }
  .save div { display: flex; gap: 8px; }
  .lead { margin: 4px 0 14px; }
  .empty { margin: 8px 0; }
  .sel { width: 210px; }
  .games { margin-top: 12px; max-height: 320px; overflow-y: auto; }
  .pn :global(.li > span:first-child) { overflow-wrap: anywhere; }
  form { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 14px; }
  form .inp { flex-basis: 100%; }
  .open { margin-top: 14px; }
</style>

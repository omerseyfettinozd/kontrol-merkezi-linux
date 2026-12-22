<script>
  // Tuş eşleştirme: her adımda tek kanal beyaz yanar, kullanıcı ekrandaki klavyede
  // yanan tuşu seçer. Çıkışın her yolunda önceki renkler ve parlaklık geri yüklenir.
  import { onDestroy, onMount, tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { control, read, session, toast, errorText } from '../state.svelte.js';
  import { CHANNELS, KEY_BY_ID, labelsOf, toHex, toRgb } from './layout.js';
  import { kb, serial, effectNow, sendEffect } from './store.svelte.js';
  import KeyboardView from './KeyboardView.svelte';

  let { disabled = false, reason = '', onclose } = $props();

  const saved = labelsOf(kb.keymap);
  let keys = $state(kb.draft ? [...kb.draft.keys] : saved);
  let step = $state(kb.draft?.step ?? Math.max(0, saved.findIndex((id) => !id)));
  let lit = $state(-1);
  let finishing = $state(false);
  let hint = $state('');
  let title = $state(null);

  const count = $derived(keys.filter(Boolean).length);
  const marked = $derived(new Set(keys.filter(Boolean)));
  const here = $derived(KEY_BY_ID.get(keys[step]));
  const ready = $derived(!disabled && !finishing && lit === step);

  let previous = null;
  let closed = false;
  let restored = false;

  const save = () => (kb.draft = { keys: [...keys], step });

  async function capture() {
    const effect = effectNow();
    let colors = kb.applied ?? [...kb.frame];
    let brightness = kb.brightness;
    try {
      const r = await read('rgb_state');
      // Efekt sürerken geri okunan ara karedir; uygulanmış harita yeğlenir.
      const moving = effect && effect !== 'static';
      if (r.colors?.length === CHANNELS && !(moving && kb.applied)) colors = r.colors.map(toHex);
      if (r.brightness != null && r.max) brightness = Math.round((r.brightness / r.max) * 100);
    } catch {
      /* eldeki harita kullanılır */
    }
    previous = { effect, colors: colors.map(toRgb), brightness };
  }

  const restore = () =>
    serial(async () => {
      if (!previous || restored) return;
      restored = true;
      await control('rgb_map', { colors: previous.colors, brightness: previous.brightness }, { key: 'calibrate', quiet: true });
      if (!previous.effect || previous.effect === 'static') return;
      if (!(await sendEffect(previous.effect, { quiet: true }))) return;
      // Ses efektinin karelerini oturum yardımcısı yollar; başka efekt gelince yakalama durmuştu.
      if (previous.effect === 'audio') await session('audio_reactive', { enabled: true }).catch(() => {});
    });

  async function close() {
    closed = true;
    await restore();
    onclose?.();
  }

  async function light() {
    const i = step;
    const ok = await serial(async () => {
      if (closed) return true;
      const colors = Array.from({ length: CHANNELS }, (_, c) => (c === i ? [255, 255, 255] : [0, 0, 0]));
      const r = await control('rgb_map', { colors, brightness: 100 }, { key: 'calibrate', quiet: true });
      if (r) lit = i;
      return !!r;
    });
    if (!ok) await close();
  }

  async function finish() {
    if (finishing || closed) return;
    finishing = true;
    closed = true;
    const list = [...keys];
    await restore();
    try {
      kb.keymap = await invoke('save_keymap', { keys: list });
      kb.draft = null;
      toast(
        kb.keymap.verified ? 'Tuş eşleştirmesi kaydedildi.' : 'Kaydedildi. 100 tuştan azı eşleştiği için tahmini eşleme sürüyor.',
        kb.keymap.verified ? 'ok' : 'warn',
      );
    } catch (e) {
      toast(errorText(e), 'bad', 7000);
    }
    onclose?.();
  }

  // Fareyle yanıtlayınca odak düğmede kalmasın: fiziksel tuş yanıt sayılmaz.
  const release = (e) => e?.detail > 0 && document.activeElement?.blur?.();

  async function answer(id, e) {
    release(e);
    if (!ready) return;
    hint = '';
    if (id) {
      const at = keys.indexOf(id);
      if (at >= 0 && at !== step) {
        keys[at] = null;
        hint = `${KEY_BY_ID.get(id).name} daha önce ${at + 1}. ışıktaydı, buraya taşındı.`;
      }
    }
    keys[step] = id;
    if (step === CHANNELS - 1) {
      save();
      return finish();
    }
    step++;
    save();
    await light();
  }

  async function back(e) {
    release(e);
    if (!ready || step === 0) return;
    hint = '';
    step--;
    save();
    await light();
  }

  async function restart(e) {
    release(e);
    if (!ready) return;
    keys = Array(CHANNELS).fill(null);
    step = 0;
    hint = '';
    save();
    await light();
  }

  onMount(async () => {
    await tick();
    title?.focus();
    await serial(capture);
    await light();
  });
  onDestroy(() => {
    closed = true;
    restore();
  });
</script>

<section class="pn" aria-label="Tuş eşleştirme">
  <div class="bar">
    <h2 tabindex="-1" bind:this={title}>Hangi tuş yanıyor?</h2>
    <span class="t2 num" role="status">{step + 1} / {CHANNELS}, {count} tuş eşleşti</span>
  </div>
  <p class="note">Klavyede yanan ışığa bak, aşağıdaki resimde o tuşa tıkla. Işık boşta kalıp sönerse fareyi oynat.{here ? ` Bu ışık için kayıtlı tuş: ${here.name}.` : ''}</p>
  <div class="mb"><i style:width="{((step + 1) / CHANNELS) * 100}%"></i></div>
  <KeyboardView {disabled} {reason} {marked} onchoose={answer} />
  <p class="note hint" aria-live="polite">{reason || hint}</p>
  <div class="bar">
    <div class="acts">
      <button type="button" class="btn" disabled={disabled || finishing} title={reason || undefined} aria-busy={!ready} onclick={(e) => answer(null, e)}>Hiçbiri yanmıyor</button>
      <button type="button" class="btn g" disabled={disabled || finishing || step === 0} title={reason || undefined} onclick={back}>Geri</button>
      <button type="button" class="btn g" disabled={disabled || finishing} title={reason || undefined} onclick={restart}>Baştan başla</button>
    </div>
    <div class="acts">
      <button type="button" class="btn g" disabled={finishing} onclick={close}>Vazgeç</button>
      <button type="button" class="btn p" disabled={disabled || finishing || count === 0} title={reason || undefined} onclick={finish}>Bitir ve kaydet</button>
    </div>
  </div>
</section>

<style>
  h2:focus { outline: none; }
  .hint { min-height: 20px; margin-bottom: 8px; }
  .acts { display: flex; gap: 8px; flex-wrap: wrap; }
</style>

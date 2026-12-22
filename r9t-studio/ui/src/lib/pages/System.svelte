<script>
  import { app } from '../state.svelte.js';
  import PageHead from '../ui/PageHead.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import General from '../system/General.svelte';
  import Modes from '../system/Modes.svelte';
  import Automation from '../system/Automation.svelte';
  import Care from '../system/Care.svelte';

  const TABS = [
    { value: 'general', label: 'Genel', sub: 'Pil, sıcaklıklar, ses ve bağlantılar.', comp: General },
    { value: 'modes', label: 'Modlarım', sub: 'Kendi modların ve karşılaştırma.', comp: Modes },
    { value: 'automation', label: 'Otomasyon', sub: 'Mod kendiliğinden ne zaman değişsin?', comp: Automation },
    { value: 'care', label: 'Bakım', sub: 'Uyku, süreçler ve servis durumu.', comp: Care },
  ];
  const tab = $derived(TABS.find((t) => t.value === app.tab) ?? TABS[0]);
</script>

<div class="pg">
  <PageHead title="Sistem" sub={tab.sub} />
  <div><Segmented label="Sistem bölümü" options={TABS} value={tab.value} onchange={(v) => (app.tab = v)} /></div>
  <tab.comp />
</div>

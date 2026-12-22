# Tasarım yenileme (2026-12-22)

Onaylı prototip: `docs/prototip/konfor.html` (tarayıcıda açılır), okunur kaynağı `docs/prototip/konfor.kaynak.html` (görseller çıkarılmış). Görünüm, ölçü, metin ve davranışta kaynak budur.

## Onaylananlar
- Mavi yok; koyu, vahşi kırmızı ve ejderha. Tek vurgu rengi. Derinlik tonla, neon yok.
- 5 sayfa: Ana ekran, Soğutma, Klavye, Ekran, Sistem (sekmeler: Genel, Modlarım, Otomasyon, Bakım). Eski özelliklerin hiçbiri kaybolmaz.
- Ana ekran mod seçimiyle başlar. Üstte ejderha gözü: fareyi izler (yukarı/aşağı da belirgin), dururken hep açık, yalnız mod seçilince ya da göze tıklanınca bir kez kırpar. Yanında yazı yok.
- Göz görünümü seçilebilir: Gerçekçi, Çizgi, Gravür (varsayılan Gravür).
- Modlar, sırayla. Her gün: Fısıltı, Sessiz, Dengeli, Günlük. Oyun: Serin, Akıcı, Güçlü, Turbo. "Sınırları kaldır" yok.
- Klavye sayfası laptopun gerçek tuş düzeni.
- Logo: 1 numara, yandan ejderha başı (`ui/src/assets/logo-kucuk.png` 104 px, uygulama simgesi `ui/src-tauri/icons/icon.png`).

## Reddedilenler
- Pul/üçgen desenler, göz yanındaki yazı bloğu, dinlenirken yarı kapalı göz kapağı, başlıklar için ayrı uzun ejderha, 2–8 numaralı logolar.

## Uygulama kuralları (ajanlar için)
1. Değer uydurma yok: her değer `app.snap`, `app.session`, `app.policy`, `app.caps` ya da mevcut komutlardan gelir. `null` → "—", asla 0 °C. Prototipteki sayılar örnektir.
2. Arkasında gerçek işlev olmayan düğme konmaz. `cap(id).ok` değilse ya da `canControl()` yanlışsa denetim devre dışı ve nedeni `title`'da.
3. Eski görünümdeki (`ui/src/lib/views/*`) her işlev yeni yerinde bulunur. Eski dosyalar işlev karşılaştırmasından sonra silindi (2026-12-22).
4. Metin: Türkçe, sade, cümle düzeni; büyük harfli etiket, "A · B · C" zinciri, emoji, "→" yok. Etiketler prototipteki gibi. Teknik gerekçe `title`'a.
5. Yalnız `ui/src/app.css` değişkenleri; elle yazılmış renk yok (klavye LED renkleri ve göz çizimi hariç).
6. WebKitGTK: `ctx.filter` ve `backdrop-filter` kullanma. Boşta sürekli animasyon/rAF/interval yok; sayfa gizliyken (`document.hidden`) iş yok. `prefers-reduced-motion` desteklenir.
7. Klavye erişimi: seçim grupları `radiogroup` + ok tuşları, `:focus-visible` görünür, her denetimin adı var. Pencere en az 1000x640; yatay taşma olmaz.
8. CSP: dış kaynak yok, satır içi script yok. Yeni npm/cargo bağımlılığı yok.
9. git, sudo, kurulum, servis yeniden başlatma, gerçek r9td'ye yazma ve donanım yok. Yalnız sana verilen dosyalar.

## Bileşen arayüzü (`ui/src/lib/ui/`)
- `Panel.svelte` `{ title, children, actions }` (actions: snippet) → `<section class="pn">`
- `Row.svelte` `{ label, hint, big, children }` → solda ad + küçük açıklama, sağda denetim/değer
- `Switch.svelte` `{ checked, label, disabled, title, onchange }` denetimli: tıklayınca `onchange(!checked)` çağırır, görünüm yalnız `checked`'den gelir
- `Segmented.svelte` `{ options: [{value,label,disabled?,title?}], value, label, disabled, wide, onchange }` radiogroup, ok tuşları
- `Slider.svelte` `{ value = $bindable(), min, max, step, label, disabled, format, oninput, onchange }` dolgulu iz, sağda `format(value)`; `onchange` bırakınca
- `Confirm.svelte` `{ label, confirmLabel, disabled, title, onconfirm }` ilk tık onay ister, "Vazgeç" çıkar
- `PageHead.svelte` `{ title, sub }` ejderha şeritli başlık, şerit `prefs.look`'tan
- Global sınıflar (`app.css`): `.btn .btn.p .btn.s .btn.g .btn.d .inp .sel .pn .two .cols2 .stack .bar .li .t2 .t3 .tb .mb .note .num .key .tip .sr`

`ui/src/lib/prefs.svelte.js`: `export const prefs` (reaktif, `localStorage['r9t-prefs']`): `look` 0|1|2 (varsayılan 2), `eye` true, `follow` true, `light` 100. `localStorage` hatasında varsayılanla çalışır.

`ui/src/lib/modes.js`: `modes(caps)` → sıralı `[{key,name,short,description,group:'daily'|'game',settings}]` (`caps.thermal_presets`'ten, sıra sunucudan); `activeKey(snap)` → `authority.active_profile`'dan anahtar (`senaryo:quiet`→`quiet`, `senaryo:balanced`→`daily_cool`, `senaryo:game`→`gaming_cool`, `senaryo:turbo`→`turbo`), yoksa `null`; `mhz(v)` → "2.400 MHz" / 0 için "Sınırsız" / null için "—".

Sayfalar `ui/src/lib/pages/`: `Home`, `Cooling`, `Keyboard`, `Display`, `System`. `app.view`: `home cooling keyboard display system`; eski adlar eşlenir (`overview→home`, `performance→cooling`, `hardware`/`profiles→system`). `app.tab` Sistem sekmesi: `general modes automation care` (`profiles→modes`).

## Sunucu sözleşmesi
`capabilities.thermal_presets[]`: `{key,name,short,description,group,settings}`. Sıra ve anahtarlar:

| key | ad | kısa | grup | boost | CPU | GPU | fan | güç |
|---|---|---|---|---|---|---|---|---|
| `library` | Fısıltı | kütüphane ve gece | daily | kapalı | 1800 | 1200 | quiet eğrisi | power-saver |
| `quiet` | Sessiz | ofis ve ders | daily | kapalı | 1800 | 1200 | auto | power-saver |
| `balanced_cool` | Dengeli | ekran kartı 1.800 MHz | daily | kapalı | 2400 | 1800 | auto | balanced |
| `daily_cool` | Günlük | ekran kartı serbest | daily | kapalı | 2400 | 0 | auto | balanced |
| `gaming_cool` | Serin | ekran kartı 2.250 MHz | game | kapalı | 0 (boost kapalıyken 2400) | 2250 | cool eğrisi | balanced |
| `smooth` | Akıcı | ekran kartı serbest | game | kapalı | 2400 | 0 | cool eğrisi | balanced |
| `sweet_spot` | Güçlü | ekran kartı 2.475 MHz | game | açık | 4900 | 2475 | cool eğrisi | balanced |
| `turbo` | Turbo | sınırsız, fanlar tam hızda | game | açık | 0 | 0 | boost | performance |

`turbo` yalnız prizde (sunucu reddeder). `stock` listede yok, ama `r9tctl load-test` için anahtar olarak çalışır.

RGB efektleri: `breathing` ve `wave` isteğe bağlı `use_map: bool` (varsayılan false = eski davranış). true iken son uygulanan harita: nefes haritanın renklerini kısar/açar, dalga haritayı soldan sağa dalga parlaklığıyla gezer. `thermal_gradient` renkleri: 45 °C `[120,14,20]`, 65 `[232,74,34]`, 78 `[255,150,60]`, 88 `[255,226,190]`, arası doğrusal.

Tuş haritası (Tauri): `keymap` → kullanıcı dosyası `$XDG_CONFIG_HOME/r9t-studio/keymap-tr-q.json` geçerliyse o, değilse gömülü dosya. `save_keymap {keys:[string|null × 126]}` (kanal sırasıyla tuş kimliği) → doğrular, atomik yazar, yeni belgeyi döndürür (`verified:true` yalnız en az 100 tuş atanmışsa). `reset_keymap` → kullanıcı dosyasını siler. Belge biçimi mevcut biçimdir; kimlik `label` alanındadır.

## Düzeltme: boşta ışık ve pilde düşük Hz
Bu iki ayar politika belgesinde değil r9t-session'dadır (`session.json`): `set_idle_timeout {seconds}` ve `set_low_hz {enabled}`. `policy.document.automation` içindeki `lighting_timeout` ve `low_hz_on_battery` alanlarını kimse okumaz.

## Sonuç (2026-12-22)

Testler: workspace `cargo test` 206, `ui/src-tauri` 13, vitest 140 geçti; clippy temiz. Hepsi sahte sysfs ile; donanım kabulü değildir.

Gerçek pencere (WebKitGTK, release derlemesi, sahte r9td ve r9t-session soketleri, ayrı ekran 1600x900):
- Beş sayfa açılıyor, mod seçimi `thermal_preset` gönderiyor ve işaretleniyor, göz fareyi izliyor.
- Ana ekran boşta 30 sn: iki süreç toplam 0,15 sn işlemci zamanı (yaklaşık %0,5).
- Bulunan hata: menü düğmelerindeki `title` ipucu penceresi sonraki tıklamayı yutuyordu (Ekran'dan Sistem'e geçiş; eski arayüzde aynı dizilim 4/4). İpucu yalnız dar pencerede bırakıldı, 5/5 tıklama ulaştı. Dar pencerede ve ipucu olan diğer denetimlerde davranış Hyprland'da denenmeli.

Program denetiminde düzeltilenler:
- r9td: dışarıdan açılan boost 2 sn içinde kapatılır; CPU tavanı kendi yazımıyla çekişmez, kayıt seli yok; açılışta mod ayarlardan tanınır; başarısız otomasyon ya da EC'ye dönüş modu etkin göstermez; uygulanan GPU tavanı görüntüde; klavye efekti ve parlaklığı yeniden başlatmada korunur; sıcaklık hedefi kapatılırken hata bildirilir; durum dosyaları atomik yazılır.
- r9t-session: pilde düşük Hz eski hızı `hz.json`'da saklar ve dönüşü yeniden dener; Hz değişimi 10 bit ve renk ayarını korur; r9td yeniden başlayınca açık oyun yeniden bildirilir; Proton VPN/Mail oyun sayılmaz; ses yakalama başka efekt gelince durur.
- r9tctl `load-test`: Ctrl-C ve hatada başlangıç ayarlarını geri yükler. Tepsi: hata masaüstü bildirimi olarak görünür.

İkinci tur (kullanıcı isteğiyle, üç ayrı denetim; bulunanların hepsi düzeltildi):
- r9td: power-profiles-daemon yanıt vermezse çağrılar 1 sn'de bırakılır (önceden sınırsız beklerdi; watchdog'u aşabilirdi). Oyun ayarları yeniden başlatmada kalıcı olmaz. Otomasyon istenen ayarları saklar, canlı okumayı değil. Açılışta her ayar ayrı yüklenir ve yeniden denenir. Koruma bitince `auto` hemen yazılır. Pilde Turbo 2 sn sonra Günlük'e geçer. Eğri modunda duran fan fark edilir (önceden her duty değişimi algılamayı sıfırlıyordu). Koruma sürerken `auto` yazılmaz.
- Arayüz: koruma sırasında tam hız düğmesi kullanıcının eğrisini silmez; hızlı kaydırıcı değişiklikleri kaybolmaz; uygulama kendini kapatmayı önermez; mod kaydı istenen değerleri saklar; efekt önizlemesi boşta durur.
- r9tctl: terminal kapanınca da temizlik yapılır; `fan-sweep` doğru modprobe dosyasını söyler.

Donanımda bakılacaklar: ppd geç açılınca başlangıç, Turbo'da fiş çekme, eğri modunda durma algılama; tuş eşleştirme ve gerçek renkler, ses efektinin yönü, Akıcı modun ölçümü, fiş çek-tak ile Hz ve 10 bit, tepsi bildirimi.

### Kurulum (2026-12-22 12:05)

`r9t-studio 0.1.0.r102.ga0b475c-1` kuruldu. `r9tctl check`: tek uyarı eski 7.2.5 kernel kalıntısı. r9td, r9t-session ve tepsi etkin; r9td açılışta son ayarları (GPU 1800 MHz dahil) geri yükledi.
Sonra `daily_cool` uygulandı ve 60 sn, 5 sn'de bir okundu: boost 32 policy'de 0, CPU tavanı 2400 MHz, GPU kilidi 0, fanlar `auto` ~2900 rpm, EC 65/59 °C.
Not: genel `cpufreq/boost` dosyası 1 kalır; geçerli olan `policy*/boost`.
Denenmedi: fiş çekip takınca boost'un geri kapanması, Turbo'da fiş çekme, eğri modunda durma algılama, uyku.

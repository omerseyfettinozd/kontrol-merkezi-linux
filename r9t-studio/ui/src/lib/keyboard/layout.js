// Slayer R9T Türkçe Q: 102 fiziksel tuş (ölçüler onaylı prototipten, birim = bir harf tuşu)
// ve 126 kanallık 6×21 ışık ızgarasıyla ilişkisi. Yalnız veri ve saf yardımcılar.

export const ROWS = 6;
export const COLS = 21;
export const CHANNELS = ROWS * COLS;
export const KW = 19.35;
export const KH = 7.2;
export const KX = 0.25;
export const KY = 0.22;
/** Sayı takımı dahil tuşların bittiği yer. */
const RIGHT = 18.85;

export const ICONS = {
  tab: 'M4 8h15M7 5 4 8l3 3M20 16H5M17 13l3 3-3 3',
  caps: 'M9 4h6v8h4l-7 8-7-8h4z',
  shift: 'M12 4 5 12h4v8h6v-8h4z',
  back: 'M20 12H5M9 8l-4 4 4 4',
  enter: 'M20 6v7H5M9 9l-4 4 4 4',
  win: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
  ai: 'M9 5h5l-3 14H6a2 2 0 0 1-2-2.500l2-9A3 3 0 0 1 9 5zM15 5h3a2 2 0 0 1 2 2.500l-2 9a3 3 0 0 1-3 2.500h-4',
  up: 'M6 15l6-6 6 6',
  down: 'M6 9l6 6 6-6',
  left: 'M15 6l-6 6 6 6',
  right: 'M9 6l6 6-6 6',
};

export const KEYS = [];
// Tanım: [kimlik, ad, yazı ya da '@simge', ek]; ek: w h kind top alt
function row(y, x, list, h = 1) {
  for (const [id, name, t, o = {}] of list) {
    const w = o.w ?? 1;
    const icon = t.startsWith('@') ? t.slice(1) : null;
    KEYS.push({ id, name, x, y, w, h: o.h ?? h, kind: o.kind ?? '', icon, text: icon ? '' : t, top: o.top ?? '', alt: o.alt ?? '' });
    x += w;
  }
}
const TR = { I: 'i_dotless', İ: 'i', Ğ: 'g_breve', Ü: 'u_umlaut', Ş: 's_cedilla', Ö: 'o_umlaut', Ç: 'c_cedilla' };
const letters = (s) => [...s].map((c) => [TR[c] ?? c.toLowerCase(), c, c]);
const F = { kind: 'f', w: 0.9425 };
const M = { kind: 'm' };
const n = (top, extra = {}) => ({ kind: 'n', top, ...extra });

row(0, 0, [
  ['esc', 'Esc', 'Esc', F],
  ...Array.from({ length: 12 }, (_, i) => [`f${i + 1}`, `F${i + 1}`, `F${i + 1}`, F]),
  ['scroll_lock', 'Scroll Lock', 'Sc', F],
  ['print_screen', 'Ekran görüntüsü', 'PrtSc', F],
  ['delete', 'Delete', 'Del', F],
  ['home', 'Home', 'Home', F],
  ['page_up', 'Sayfa yukarı', 'PgUp', F],
  ['page_down', 'Sayfa aşağı', 'PgDn', F],
  ['end', 'End', 'End', F],
], 0.66);
row(0.74, 0, [
  ['double_quote', 'Çift tırnak', '"', { w: 0.75, top: 'é' }],
  ['1', '1', '1', { top: '!', alt: '>' }],
  ['2', '2', '2', { top: "'", alt: '£' }],
  ['3', '3', '3', { top: '^', alt: '#' }],
  ['4', '4', '4', { top: '+', alt: '$' }],
  ['5', '5', '5', { top: '%', alt: '½' }],
  ['6', '6', '6', { top: '&' }],
  ['7', '7', '7', { top: '/', alt: '{' }],
  ['8', '8', '8', { top: '(', alt: '[' }],
  ['9', '9', '9', { top: ')', alt: ']' }],
  ['0', '0', '0', { top: '=', alt: '}' }],
  ['asterisk', 'Yıldız', '*', { top: '?', alt: '\\' }],
  ['minus', 'Tire', '-', { top: '_', alt: '|' }],
  ['backspace', 'Geri sil', '@back', { w: 2 }],
]);
row(1.74, 0, [
  ['tab', 'Tab', '@tab', { w: 1.25 }],
  ...letters('QWERTYUIOPĞÜ'),
  ['enter', 'Enter', '@enter', { w: 1.5, h: 2, kind: 'iso' }],
]);
row(2.74, 0, [
  ['caps_lock', 'Caps Lock', '@caps', { w: 1.5 }],
  ...letters('ASDFGHJKLŞİ'),
  ['comma', 'Virgül', ',', { top: ';' }],
]);
row(3.74, 0, [
  ['shift_l', 'Sol Shift', '@shift'],
  ['less', 'Küçüktür', '<', { top: '>' }],
  ...letters('ZXCVBNMÖÇ'),
  ['period', 'Nokta', '.', { top: ':' }],
  ['shift_r', 'Sağ Shift', '@shift', { w: 2.75 }],
]);
row(4.74, 0, [
  ['ctrl_l', 'Sol Ctrl', 'Ctrl', M],
  ['fn', 'Fn', 'Fn', M],
  ['win', 'Windows', '@win'],
  ['alt_l', 'Sol Alt', 'Alt', M],
  ['space', 'Boşluk', '', { w: 5 }],
  ['alt_gr', 'AltGr', 'AltGr', M],
  ['copilot', 'Copilot', '@ai', { w: 1.75 }],
]);
row(4.74, 12.75, [['up', 'Yukarı ok', '@up']]);
row(5.74, 11.75, [['left', 'Sol ok', '@left'], ['down', 'Aşağı ok', '@down'], ['right', 'Sağ ok', '@right']]);
row(0.74, 14.85, [
  ['num_lock', 'Num Lock', 'Num', M],
  ['num_divide', 'Sayı takımı bölü', '/', M],
  ['num_multiply', 'Sayı takımı çarpı', '*', M],
  ['num_minus', 'Sayı takımı eksi', '−', M],
]);
row(1.74, 14.85, [
  ['num_7', 'Sayı takımı 7', 'Home', n('7')],
  ['num_8', 'Sayı takımı 8', '▲', n('8')],
  ['num_9', 'Sayı takımı 9', 'PgUp', n('9')],
  ['num_plus', 'Sayı takımı artı', '+', { kind: 'm', h: 2 }],
]);
row(2.74, 14.85, [
  ['num_4', 'Sayı takımı 4', '◀', n('4')],
  ['num_5', 'Sayı takımı 5', '5'],
  ['num_6', 'Sayı takımı 6', '▶', n('6')],
]);
row(3.74, 14.85, [
  ['num_1', 'Sayı takımı 1', 'End', n('1')],
  ['num_2', 'Sayı takımı 2', '▼', n('2')],
  ['num_3', 'Sayı takımı 3', 'PgDn', n('3')],
  ['num_enter', 'Sayı takımı Enter', '@enter', { h: 2 }],
]);
row(4.74, 14.85, [
  ['num_0', 'Sayı takımı 0', 'Ins', n('0', { w: 2 })],
  ['num_decimal', 'Sayı takımı virgül', 'Del', n(',')],
]);

export const KEY_BY_ID = new Map(KEYS.map((k) => [k.id, k]));
export const center = (k) => [k.x + k.w / 2, k.y + k.h / 2];

/** Kapladığı dikdörtgenler; ISO Enter'ın alt yarısı dardır (sol altı Caps sırasına ait). */
export function rects(k) {
  if (k.kind !== 'iso') return [[k.x, k.y, k.w, k.h]];
  return [[k.x, k.y, k.w, 1], [k.x + 0.25, k.y + 1, k.w - 0.25, 1]];
}

/** Üstten sıra 0..5 (yarım satırdaki oklar en alt sıradadır). */
export const rowOf = (k) => (k.y < 0.5 ? 0 : Math.min(5, Math.floor(k.y - 0.74) + 1));
const ROWS_OF_KEYS = Array.from({ length: ROWS }, (_, r) => KEYS.filter((k) => rowOf(k) === r).sort((a, b) => a.x - b.x));

/** Eşleştirme yapılmadan tahmin: ite_8291 düzeninde kanal satırı 0 en alt sıra,
 *  sütun tuşun yatay yerinden; her tuşa ayrı bir kanal. */
function estimate() {
  const idOf = Array(CHANNELS).fill(null);
  ROWS_OF_KEYS.forEach((keys, r) => {
    const cols = keys.map((k) => Math.round((center(k)[0] / RIGHT) * (COLS - 1)));
    for (let i = 1; i < cols.length; i++) cols[i] = Math.max(cols[i], cols[i - 1] + 1);
    for (let i = cols.length - 1; i >= 0; i--) cols[i] = Math.min(cols[i], COLS - (cols.length - i));
    keys.forEach((k, i) => (idOf[(ROWS - 1 - r) * COLS + cols[i]] = k.id));
  });
  return idOf;
}

/** Tuş haritası belgesinden kanal başına tuş kimliği (tanınmayan kimlik yok sayılır). */
export const labelsOf = (doc) =>
  Array.from({ length: CHANNELS }, (_, i) => (KEY_BY_ID.has(doc?.keys?.[i]?.label) ? doc.keys[i].label : null));

const channelsOf = (idOf) => {
  const m = new Map();
  idOf.forEach((id, i) => id && m.set(id, [...(m.get(id) ?? []), i]));
  return m;
};

export function mapping(doc) {
  let idOf = doc?.verified === true ? labelsOf(doc) : null;
  const verified = !!idOf?.some(Boolean);
  if (!verified) idOf = estimate();
  return { verified, idOf, channels: channelsOf(idOf) };
}

/** Kanalın klavyedeki yeri [sütun 0..20, yukarıdan 0..5]; tuşu olmayan kanal ızgaradan. */
export function position(i, map) {
  const k = KEY_BY_ID.get(map.idOf[i]);
  if (!k) return [i % COLS, ROWS - 1 - Math.floor(i / COLS)];
  return [(center(k)[0] / RIGHT) * 20, Math.min(5, k.y + k.h / 2)];
}

export const toHex = (c) => '#' + c.map((v) => v.toString(16).padStart(2, '0')).join('');
export const toRgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));

const mix = (a, b, t) => toHex(a.map((v, i) => Math.round(v + (b[i] - v) * t)));
export const PATTERNS = {
  kizil: ([c, r]) => mix([74, 8, 14], [200, 36, 38], (0.5 + 0.5 * Math.sin(c * 0.42 + r * 0.7)) ** 1.3),
  kor: ([c, r]) => mix([110, 14, 18], [255, 150, 70], Math.min(1, Math.max(0, (r + Math.sin(c * 0.9) * 0.8) / 5.5))),
  beyaz: () => '#f3e9e4',
};
export const patternFrame = (name, map) => Array.from({ length: CHANNELS }, (_, i) => PATTERNS[name](position(i, map)));

/** docs/17 sıcaklık renkleri, arası doğrusal. */
export function thermalColor(t) {
  const s = [[45, [120, 14, 20]], [65, [232, 74, 34]], [78, [255, 150, 60]], [88, [255, 226, 190]]];
  if (t <= s[0][0]) return toHex(s[0][1]);
  for (let i = 1; i < s.length; i++) {
    const [b, q] = s[i], [a, p] = s[i - 1];
    if (t <= b) return mix(p, q, (t - a) / (b - a));
  }
  return toHex(s.at(-1)[1]);
}

const LETTERS = new Set([...'ABCÇDEFGĞHIİJKLMNOÖPQRSŞTUÜVWXYZ']);
export const GROUPS = [
  { name: 'F tuşları', f: (k) => /^f\d+$/.test(k.id) },
  { name: 'Rakamlar', f: (k) => /^\d$/.test(k.id) },
  { name: 'Harfler', f: (k) => LETTERS.has(k.text) },
  { name: 'WASD', f: (k) => ['w', 'a', 's', 'd'].includes(k.id) },
  { name: 'Yön tuşları', f: (k) => ['up', 'down', 'left', 'right'].includes(k.id) },
  { name: 'Sayı takımı', f: (k) => k.id.startsWith('num_') },
];

/** Ok tuşuyla gezinme: yanlar aynı sırada, yukarı/aşağı komşu sırada en yakın tuş. */
export function neighbor(id, arrow) {
  const k = KEY_BY_ID.get(id);
  const r = rowOf(k);
  if (arrow === 'ArrowLeft' || arrow === 'ArrowRight') {
    const list = ROWS_OF_KEYS[r];
    return list[list.indexOf(k) + (arrow === 'ArrowLeft' ? -1 : 1)]?.id ?? id;
  }
  const list = ROWS_OF_KEYS[r + (arrow === 'ArrowUp' ? -1 : 1)];
  if (!list) return id;
  const x = center(k)[0];
  return list.reduce((a, b) => (Math.abs(center(b)[0] - x) < Math.abs(center(a)[0] - x) ? b : a)).id;
}

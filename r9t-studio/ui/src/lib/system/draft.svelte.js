// Otomasyonun kaydedilmemiş değişiklikleri. Yalnız dokunulan alanlar tutulur ve kayıt
// anında en yeni belgenin üstüne işlenir; sekme ya da politika yenilemesi ezmez.
// Seçim kodu: '' yok, 'm:<anahtar>' hazır mod, 'p:<ad>' kayıtlı mod.
import { app } from '../state.svelte.js';
import { modes } from '../modes.js';
import { clone, copyOf, COPY_SUFFIX } from './common.js';

export const SLOTS = ['startup', 'ac', 'battery'];

export const draft = $state({ slots: {}, apps: {} });

export function discard() {
  draft.slots = {};
  draft.apps = {};
}

export function token(doc, name) {
  if (!name) return '';
  const m = doc.profiles[name] && copyOf(name, doc.profiles[name]);
  return m ? `m:${m.key}` : `p:${name}`;
}

export const slotToken = (doc, slot) => draft.slots[slot] ?? token(doc, doc.automation[slot]);

export function setSlot(doc, slot, value) {
  if (value === token(doc, doc.automation[slot])) delete draft.slots[slot];
  else draft.slots[slot] = value;
}

/** Gösterilecek kurallar: belge + değişiklikler. */
export function rules(doc) {
  const out = new Map(doc.automation.apps.map((r) => [r.executable, token(doc, r.profile)]));
  for (const [exe, value] of Object.entries(draft.apps)) {
    if (value == null) out.delete(exe);
    else out.set(exe, value);
  }
  return [...out].map(([executable, value]) => ({ executable, value }));
}

export function setRule(doc, exe, value) {
  const saved = doc.automation.apps.find((r) => r.executable === exe);
  if ((value == null && !saved) || (saved && value === token(doc, saved.profile))) delete draft.apps[exe];
  else draft.apps[exe] = value;
}

export const dirty = (doc) =>
  !!doc &&
  (Object.entries(draft.slots).some(([k, v]) => v !== token(doc, doc.automation[k])) ||
    Object.entries(draft.apps).some(([exe, v]) => {
      const saved = doc.automation.apps.find((r) => r.executable === exe);
      return v == null ? !!saved : !saved || v !== token(doc, saved.profile);
    }));

/** Hazır modu belgeye koyar, kuralın göstereceği adı döndürür. */
function addCopy(next, mode) {
  let name = mode.name;
  const present = next.profiles[name];
  if (present && !copyOf(name, present)) name += COPY_SUFFIX;
  if (!next.profiles[name] && Object.keys(next.profiles).length >= 100) throw new Error('En fazla 100 kayıtlı mod olabilir; önce birini silin.');
  next.profiles[name] = clone(mode.settings);
  return name;
}

/** Değişiklikleri verilen (en yeni) belgenin kopyasına işler. Olmayan moda bağlanırsa hata verir. */
export function merge(doc) {
  const next = clone(doc);
  const list = modes(app.caps);
  const resolve = (value) => {
    if (!value) return null;
    const id = value.slice(2);
    if (value.startsWith('m:')) {
      const mode = list.find((m) => m.key === id);
      if (!mode) throw new Error('Mod listesi alınamadı.');
      return addCopy(next, mode);
    }
    if (!next.profiles[id]) throw new Error(`"${id}" modu artık yok; seçimi değiştirin.`);
    return id;
  };
  // Dokunulmayan kurallardaki eskimiş hazır mod kopyaları da güncellenir.
  const used = [...SLOTS.map((k) => next.automation[k]), ...next.automation.apps.map((r) => r.profile)];
  for (const name of new Set(used)) {
    const mode = name && next.profiles[name] && copyOf(name, next.profiles[name]);
    if (mode) next.profiles[name] = clone(mode.settings);
  }
  for (const [slot, value] of Object.entries(draft.slots)) next.automation[slot] = resolve(value);
  for (const [exe, value] of Object.entries(draft.apps)) {
    const i = next.automation.apps.findIndex((r) => r.executable === exe);
    if (value == null) {
      if (i >= 0) next.automation.apps.splice(i, 1);
    } else if (i >= 0) next.automation.apps[i].profile = resolve(value);
    else next.automation.apps.push({ executable: exe, profile: resolve(value) });
  }
  if (next.automation.apps.length > 32) throw new Error('En fazla 32 uygulama kuralı.');
  return next;
}

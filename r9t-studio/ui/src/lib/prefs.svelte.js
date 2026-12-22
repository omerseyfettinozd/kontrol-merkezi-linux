// Arayüz tercihleri (yalnız görünüm; donanıma dokunmaz). localStorage kullanılamazsa
// varsayılanla çalışır ve değişiklikler oturum boyunca tutulur.
const KEY = 'r9t-prefs';
const DEFAULTS = { look: 2, eye: true, follow: true, light: 100 };

const CLEAN = {
  look: (v) => ([0, 1, 2].includes(v) ? v : DEFAULTS.look),
  eye: (v) => (typeof v === 'boolean' ? v : DEFAULTS.eye),
  follow: (v) => (typeof v === 'boolean' ? v : DEFAULTS.follow),
  light: (v) => (Number.isFinite(v) ? Math.min(130, Math.max(40, v)) : DEFAULTS.light),
};

function load() {
  let stored = null;
  try {
    stored = JSON.parse(localStorage.getItem(KEY));
  } catch {
    /* depo yok ya da bozuk */
  }
  return Object.fromEntries(Object.keys(DEFAULTS).map((k) => [k, CLEAN[k](stored?.[k])]));
}

const data = $state(load());

function save() {
  try {
    localStorage.setItem(KEY, JSON.stringify(data));
  } catch {
    /* depo yazılamıyor */
  }
}

export const prefs = {};
for (const k of Object.keys(DEFAULTS)) {
  Object.defineProperty(prefs, k, {
    enumerable: true,
    get: () => data[k],
    set: (v) => {
      data[k] = CLEAN[k](v);
      save();
    },
  });
}

// Sürükleyerek boyama: iki işaretçi olayı arasındaki yol örneklenir, hızlı
// sürüklemede boşluk kalmaz. Hedefler `data-paint` taşır; sağ tık rengi alır.
const STEP = 4;

export function painter(node, options) {
  let o = options;
  let last = null;
  const target = (el) => {
    const hit = el?.closest?.('[data-paint]');
    return hit && node.contains(hit) && !hit.disabled ? hit.dataset.paint : null;
  };
  const down = (e) => {
    const t = target(e.target);
    if (t == null || e.button !== 0 || !o.enabled) return;
    e.preventDefault();
    last = [e.clientX, e.clientY];
    o.paint(t);
  };
  const move = (e) => {
    if (!last) return;
    if (!(e.buttons & 1) || !o.enabled) return void (last = null);
    const [x, y] = last;
    const dx = e.clientX - x, dy = e.clientY - y;
    const steps = Math.max(1, Math.ceil(Math.hypot(dx, dy) / STEP));
    let prev = null;
    for (let k = 1; k <= steps; k++) {
      const t = target(document.elementFromPoint?.(x + (dx * k) / steps, y + (dy * k) / steps));
      if (t != null && t !== prev) o.paint(t);
      prev = t;
    }
    last = [e.clientX, e.clientY];
  };
  const stop = () => (last = null);
  const menu = (e) => {
    e.preventDefault();
    const t = target(e.target);
    if (t != null && o.enabled) o.pick?.(t);
  };
  node.addEventListener('pointerdown', down);
  node.addEventListener('contextmenu', menu);
  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', stop);
  window.addEventListener('pointercancel', stop);
  window.addEventListener('blur', stop);
  return {
    update: (next) => (o = next),
    destroy() {
      node.removeEventListener('pointerdown', down);
      node.removeEventListener('contextmenu', menu);
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', stop);
      window.removeEventListener('pointercancel', stop);
      window.removeEventListener('blur', stop);
    },
  };
}

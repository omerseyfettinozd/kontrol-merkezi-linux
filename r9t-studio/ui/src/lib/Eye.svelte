<script module>
  import skinUrl from '../assets/goz-gercek.webp';
  import lidUrl from '../assets/goz-gercek-kapak.webp';
  import irisCoolUrl from '../assets/iris-serin.webp';
  import irisHotUrl from '../assets/iris-sicak.webp';
  import grainUrl from '../assets/gravur-doku.webp';
  import lineUrl from '../assets/goz-cizgi.webp';
  import engraveUrl from '../assets/goz-gravur.webp';

  // Görünüm başına gereken görseller; yalnız seçili görünümünkiler yüklenir.
  const NEEDS = [
    { skin: skinUrl, lid: lidUrl, i0: irisCoolUrl, i1: irisHotUrl },
    { c1: lineUrl },
    { c3: engraveUrl, grain: grainUrl },
  ];
  const HEAD = [skinUrl, lineUrl, engraveUrl];

  // Yüklenen görseller sayfalar arasında gezinirken elde kalır.
  const cache = new Map();
  function load(url) {
    let e = cache.get(url);
    if (!e) {
      e = { img: new Image(), done: false };
      e.promise = new Promise((resolve, reject) => {
        e.img.onload = () => {
          e.done = true;
          resolve(e.img);
        };
        e.img.onerror = () => {
          cache.delete(url);
          reject(new Error(url));
        };
      });
      e.img.src = url;
      cache.set(url, e);
    }
    return e;
  }

  /* Göz, yakın çekim fotoğrafın piksel düzeninde çizilir (1344x756); kafa görselindeki yeri: x305 y171, ölçek .544 */
  const UP = [[462, 440], [470, 402], [484, 372], [503, 348], [530, 325], [562, 306], [600, 290], [640, 280], [685, 275], [735, 274], [785, 281], [825, 293], [855, 308], [882, 327], [900, 345], [906, 360]];
  const LO = [[462, 440], [464, 456], [474, 476], [490, 494], [515, 507], [545, 520], [580, 532], [620, 541], [660, 544], [700, 541], [740, 531], [776, 515], [806, 496], [833, 473], [857, 447], [877, 420], [891, 396], [901, 374], [906, 360]];
  const X0 = 462, X1 = 906, CX = 684, CY = 408, R = 194;

  const cl = (v, a, b) => Math.min(b, Math.max(a, v));
  function at(P, x) {
    if (x <= P[0][0]) return P[0][1];
    for (let i = 1; i < P.length; i++) {
      if (x <= P[i][0]) {
        const a = P[i - 1], b = P[i];
        return a[1] + ((b[1] - a[1]) * (x - a[0])) / (b[0] - a[0] || 1);
      }
    }
    return P[P.length - 1][1];
  }
  function smooth(o, n) {
    for (let k = 0; k < n; k++) {
      const c = o.map((p) => [...p]);
      for (let i = 1; i < o.length - 1; i++) for (const j of [1, 2]) o[i][j] = (c[i - 1][j] + 2 * c[i][j] + c[i + 1][j]) / 4;
    }
    const m = Math.max(...o.map((p) => p[2] - p[1]));
    o.forEach((p) => (p[3] = (p[2] - p[1]) * 0.45 + m * 0.55));
    return o;
  }
  /* kapak kenarı: göz küresinin üstünden kayan yay, köşelerde alt kapağa oturur */
  const lidY = (p, c) => Math.min(p[2], p[1] + p[3] * c);

  const XS = [];
  for (let x = X0; x <= X1; x += 2) XS.push([x, at(UP, x), at(LO, x)]);
  smooth(XS, 30);

  // Çizgi (1) ve gravür (2) görünümlerinin mercek çokgenleri.
  const mk = (U, L) => {
    const o = [];
    for (let x = U[0][0]; x <= U[U.length - 1][0]; x += 2) o.push([x, at(U, x), at(L, x)]);
    return smooth(o, 14);
  };
  const FL = [
    null,
    {
      k: 'c1',
      q: mk(
        [[576, 421], [590, 411], [605, 394], [622, 376], [640, 363], [660, 357], [680, 355], [700, 357], [720, 362], [733, 367]],
        [[576, 421], [592, 420], [610, 421], [630, 426], [650, 428], [670, 427], [690, 420], [706, 410], [720, 395], [729, 380], [733, 367]],
      ),
      cx: 661, cy: 391, r: 53, w: 1230, h: 410, py: 385, fit: 1,
    },
    {
      k: 'c3',
      q: mk(
        [[597, 357], [612, 355], [630, 352], [650, 350], [675, 351], [695, 356], [715, 364], [732, 376], [742, 385], [747, 393]],
        [[597, 357], [600, 370], [606, 382], [618, 395], [634, 407], [650, 414], [670, 418], [690, 418], [712, 413], [728, 408], [741, 402], [747, 393]],
      ),
      cx: 676, cy: 381, r: 47, w: 1150, h: 330, py: 372,
    },
  ];

  const mix = (a, b, t) => 'rgb(' + a.map((v, i) => Math.round(v + (b[i] - v) * t)) + ')';
  const SPEED = { gx: 11, gy: 11, o: 9, pw: 5, ht: 2.2 };

  /*
   * Kornea yansıması bir kez hazırlanır. WebKitGTK'de ctx.filter olmadığı için
   * yumuşaklık, şekli küçük kaydırmalarla toplayarak (kutu bulanıklığı) elde edilir.
   */
  const REFL = { x: -190, y: -64, w: 272, h: 124 };
  let reflection;
  function makeReflection() {
    const sharp = document.createElement('canvas'), soft = document.createElement('canvas');
    sharp.width = soft.width = REFL.w;
    sharp.height = soft.height = REFL.h;
    const s = sharp.getContext('2d'), o = soft.getContext('2d');
    if (!s || !o) return null;
    s.translate(-REFL.x, -REFL.y);
    const g = s.createLinearGradient(-20, -40, 20, 40);
    g.addColorStop(0, 'rgba(236,226,226,.86)');
    g.addColorStop(0.5, 'rgba(196,184,186,.62)');
    g.addColorStop(1, 'rgba(150,130,130,.34)');
    s.fillStyle = g;
    s.beginPath();
    s.moveTo(-54, -30);
    s.quadraticCurveTo(0, -44, 50, -30);
    s.quadraticCurveTo(60, -2, 57, 28);
    s.quadraticCurveTo(24, 28, -14, 36);
    s.quadraticCurveTo(-26, 4, -54, -30);
    s.closePath();
    s.fill();
    s.fillStyle = 'rgba(150,120,116,.30)';
    s.beginPath();
    s.ellipse(-150, 14, 24, 15, -0.35, 0, 7);
    s.fill();
    const taps = [[0, 0]];
    for (const [r, n] of [[2.2, 6], [4.4, 10]]) for (let i = 0; i < n; i++) taps.push([r * Math.cos((i / n) * 6.283), r * Math.sin((i / n) * 6.283)]);
    o.globalCompositeOperation = 'lighter';
    o.globalAlpha = 1 / taps.length;
    for (const [dx, dy] of taps) o.drawImage(sharp, dx, dy);
    return soft;
  }
</script>

<script>
  import { onMount, untrack } from 'svelte';

  let { look = 2, follow = true, light = 100, temp = null, blinkKey = 0 } = $props();

  let root = $state();
  let canvas = $state();
  let skinEl = $state();
  let shown = $state(-1);

  let cx = null;
  let images = null;
  let active = 0;
  let want = -1;
  let alive = false;
  let raf = 0;
  let last = 0;
  let need = false;
  let blinking = false;
  let seenBlink;
  const cur = { gx: 0, gy: 0, o: 1, pw: 0.2, ht: 0.2 };
  const to = { ...cur };

  const still = () => !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
  const cover = () => cl((1 - cur.o) * 1.08, 0, 1);

  function geo() {
    const r = canvas.getBoundingClientRect(), W = r.width, H = r.height;
    if (active) {
      const f = FL[active];
      const k = Math[f.fit ? 'min' : 'max'](W / f.w, H / f.h), x0 = W / 2 - 672 * k, y0 = H / 2 - f.py * k;
      return { r, W, H, k, s: k * 0.36, ex: x0 + f.cx * k, ey: y0 + f.cy * k, x0, y0 };
    }
    const k = Math.max(W / 1344, H / 756, Math.min(H / 330, W / 900));
    const px = 305 + CX * 0.544, py = 171 + CY * 0.544;
    const x0 = cl(W / 2 - px * k, W - 1344 * k, 0), y0 = cl(H * 0.54 - py * k, H - 756 * k, 0);
    return { r, W, H, k, s: k * 0.544, ex: x0 + px * k, ey: y0 + py * k, x0, y0 };
  }

  function fit(W, H) {
    const d = window.devicePixelRatio || 1, w = Math.round(W * d), h = Math.round(H * d);
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    cx.setTransform(d, 0, 0, d, 0, 0);
    cx.clearRect(0, 0, W, H);
  }

  function placeSkin({ W, k, x0, y0 }) {
    if (!W) return;
    const q = skinEl.style;
    q.width = 1344 * k + 'px';
    q.height = 756 * k + 'px';
    q.left = x0 + 'px';
    q.top = y0 + 'px';
    q.filter = canvas.style.filter = light === 100 ? '' : `brightness(${light / 100})`;
  }

  /* çizgi ve gravür */
  function drawFlat() {
    const f = FL[active], G = geo(), { W, H, k, x0, y0 } = G;
    if (!W || !H) return;
    fit(W, H);
    const c = cx, q = f.q, n = active === 1, cc = cover(), ink = n ? '#1d191a' : '#120f10', Rr = f.r, t = cl(cur.ht, 0, 1);
    c.save();
    c.translate(x0, y0);
    c.scale(k, k);
    c.lineCap = c.lineJoin = 'round';
    const lens = (o) => {
      c.beginPath();
      for (const p of q) c.lineTo(p[0], p[1] - o);
      for (let i = q.length - 1; i >= 0; i--) c.lineTo(q[i][0], q[i][2] + o);
      c.closePath();
    };
    lens(1.5);
    c.save();
    c.clip();
    c.fillStyle = n ? ink : '#b9a79a';
    c.fillRect(560, 340, 200, 100);
    if (!n) {
      c.fillStyle = 'rgba(70,40,38,.42)';
      c.beginPath();
      for (const p of q) c.lineTo(p[0], p[1] - 3);
      for (let i = q.length - 1; i >= 0; i--) c.lineTo(q[i][0], q[i][1] + 14);
      c.closePath();
      c.fill();
    }
    const ix = cur.gx * (n ? 27 : 24), iy = cur.gy * (n ? 19 : 17);
    c.save();
    c.translate(f.cx + ix, f.cy + iy);
    c.scale(Math.sqrt(1 - 0.22 * cur.gx * cur.gx), 1);
    const disc = (m, col) => {
      c.fillStyle = col;
      c.beginPath();
      c.arc(0, 0, m, 0, 7);
      c.fill();
    };
    const A1 = mix([201, 138, 58], [214, 92, 38], t), A2 = mix([140, 88, 36], [140, 44, 26], t);
    if (!n) disc(Rr + 6, ink);
    disc(Rr, n ? A1 : A2);
    if (!n) disc(Rr - 7, A1);
    c.strokeStyle = n ? mix([122, 72, 26], [120, 36, 20], t) : A2;
    c.lineWidth = n ? 1.3 : 2.4;
    if (n) {
      for (const [m, a, b] of [[Rr - 7, 2.2, 2.9], [Rr - 7, 0.25, 0.8], [Rr - 5, 3.6, 4.35], [Rr - 10, 3.75, 4.3], [Rr - 5, 5.05, 5.8], [Rr - 10, 5.1, 5.7]]) {
        c.beginPath();
        c.arc(0, 0, m, a, b);
        c.stroke();
      }
    } else {
      for (let i = 0; i < 22; i++) {
        const a = (i / 22) * 6.283 + 0.14;
        if (Math.abs(Math.cos(a)) < 0.3) continue;
        const u = 22 + (i % 3) * 2, v = 33 + ((i * 7) % 5);
        c.strokeStyle = Math.sin(a) > 0.1 ? mix([232, 190, 120], [240, 150, 90], t) : A2;
        c.beginPath();
        c.moveTo(Math.cos(a) * u, Math.sin(a) * u);
        c.lineTo(Math.cos(a) * v, Math.sin(a) * v);
        c.stroke();
      }
    }
    const pw = Rr * (cur.pw * 0.85 + 0.02), ph = Rr * (n ? 0.62 : 0.66);
    const slit = (a, b, col) => {
      c.fillStyle = col;
      c.beginPath();
      c.moveTo(0, -b);
      c.quadraticCurveTo(a * 2, 0, 0, b);
      c.quadraticCurveTo(-a * 2, 0, 0, -b);
      c.fill();
    };
    if (!n) slit(pw + 4, ph + 6, A2);
    slit(pw, ph, ink);
    c.restore();
    if (!n) {
      c.fillStyle = 'rgba(20,12,12,.34)';
      c.beginPath();
      for (const p of q) c.lineTo(p[0], p[1] - 3);
      for (let i = q.length - 1; i >= 0; i--) c.lineTo(q[i][0], lidY(q[i], cc) + 9);
      c.closePath();
      c.fill();
      c.fillStyle = '#e4d8cd';
      c.save();
      c.translate(f.cx - 14 + ix * 0.6, Math.max(366 + iy * 0.5, lidY(q[38], cc) + 11));
      c.beginPath();
      c.moveTo(-15, 0);
      c.quadraticCurveTo(0, -5, 11, 0);
      c.quadraticCurveTo(12, 5, 6, 5);
      c.quadraticCurveTo(-4, 5, -15, 0);
      c.fill();
      c.restore();
    }
    /* kırpma sırasında kapak */
    const N = q.length - 1;
    const tp = (i, e) => Math.pow(Math.sin(Math.PI * cl(i / N, 0, 1)), e);
    const band = (v, a, b, col, e = 0.6, m = 0, z = N) => {
      c.fillStyle = col;
      c.beginPath();
      for (let i = m; i <= z; i++) c.lineTo(q[i][0], lidY(q[i], v) + a * tp(z - m < N ? ((i - m) / (z - m)) * N : i, e));
      for (let i = z; i >= m; i--) c.lineTo(q[i][0], lidY(q[i], v) + b * tp(z - m < N ? ((i - m) / (z - m)) * N : i, e));
      c.closePath();
      c.fill();
    };
    if (cc > 0.004) {
      const a = cl(cc * 9, 0, 1);
      c.save();
      c.beginPath();
      for (const p of q) c.lineTo(p[0], p[1] - 3);
      for (let i = N; i >= 0; i--) c.lineTo(q[i][0], lidY(q[i], cc));
      c.closePath();
      c.clip();
      if (n) {
        c.fillStyle = ink;
        c.fillRect(560, 330, 200, 110);
        if (cc > 0.12) band(cc * 0.55, -0.7, 0.7, 'rgba(142,36,38,.55)', 0.8, 8, N - 10);
      } else {
        c.drawImage(images.grain, 588, 344, 170, 82);
        c.fillStyle = 'rgba(62,20,24,.22)';
        c.fillRect(588, 340, 170, 90);
        /* üst kıvrımın gölgesi, kenarda ışık alan ince et çizgisi */
        c.fillStyle = 'rgba(38,12,15,.62)';
        c.beginPath();
        for (const p of q) c.lineTo(p[0], p[1] - 3);
        for (let i = N; i >= 0; i--) c.lineTo(q[i][0], q[i][1] + Math.min(9, (lidY(q[i], cc) - q[i][1]) * 0.42) * tp(i, 0.5));
        c.closePath();
        c.fill();
        if (cc > 0.16) {
          band(cc * 0.6, -0.9, 0.9, '#1c0d0f', 1.1, 14, N - 20);
          if (cc > 0.4) band(cc * 0.36, -0.7, 0.7, '#1c0d0f', 1.1, 24, N - 28);
        }
        band(cc, -6.6 * a, -3.4, '#a9625c', 0.75, 3, N - 4);
        band(cc, -5.4 * a, -4.2, '#d2a89d', 1.6, 18, N - 26);
      }
      c.restore();
      band(cc, -3.6, 1.4, ink, 0.45);
    }
    if (n) {
      lens(0);
      c.strokeStyle = ink;
      c.lineWidth = 9;
      c.stroke();
      if (cc > 0.004) band(cc, -2.4, 0.6, '#8e2426', 0.4);
    } else {
      band(0, -4, cc > 0.004 ? 1.2 : 3.4, ink, 0.3);
      c.beginPath();
      for (const p of q) c.lineTo(p[0], p[2]);
      c.strokeStyle = ink;
      c.lineWidth = 5;
      c.stroke();
      c.beginPath();
      c.arc(q[0][0] + 1, q[0][1] + 1, 2.6, 0, 7);
      c.arc(q[N][0] - 1, q[N][1], 2.6, 0, 7);
      c.fillStyle = ink;
      c.fill();
    }
    c.restore();
    c.restore();
    placeSkin(G);
  }

  /* gerçekçi */
  function drawReal() {
    const G = geo(), { W, H, s, k, x0, y0 } = G;
    if (!W || !H) return;
    fit(W, H);
    const c = cx, cc = cover();
    let g;
    c.save();
    c.translate(x0 + 305 * k, y0 + 171 * k);
    c.scale(s, s);
    c.beginPath();
    for (const q of XS) c.lineTo(q[0], q[1] - 4);
    for (let i = XS.length - 1; i >= 0; i--) c.lineTo(XS[i][0], XS[i][2] + 4);
    c.closePath();
    c.clip();
    /* göz akı: koyu, ıslak et rengi */
    g = c.createRadialGradient(CX, CY, 120, CX, CY, 250);
    g.addColorStop(0, '#2a1210');
    g.addColorStop(0.45, '#4a2824');
    g.addColorStop(0.75, '#3a1c19');
    g.addColorStop(1, '#160908');
    c.fillStyle = g;
    c.fillRect(X0 - 8, 260, 460, 300);
    c.lineCap = 'round';
    for (const [a, b, e, f, w] of [[902, 360, 850, 350, 1.4], [899, 376, 840, 392, 1.8], [888, 398, 842, 404, 1.1], [893, 346, 848, 328, 1.2], [466, 440, 520, 424, 1.6], [470, 410, 524, 398, 1.2], [476, 470, 530, 456, 1.3]]) {
      c.strokeStyle = 'rgba(150,48,40,.42)';
      c.lineWidth = w;
      c.beginPath();
      c.moveTo(a, b);
      c.quadraticCurveTo((a + e) / 2, b + (f - b) * 0.1 + 7, e, f);
      c.stroke();
    }
    g = c.createLinearGradient(0, 275, 0, 545);
    g.addColorStop(0, 'rgba(8,3,3,.75)');
    g.addColorStop(0.42, 'rgba(8,3,3,.12)');
    g.addColorStop(0.6, 'rgba(255,190,175,.10)');
    g.addColorStop(1, 'rgba(8,3,3,.55)');
    c.fillStyle = g;
    c.fillRect(X0 - 8, 260, 460, 300);
    const ix = cur.gx * 84, iy = cur.gy * 62, sx = Math.sqrt(1 - 0.26 * cur.gx * cur.gx), sy = Math.sqrt(1 - 0.1 * cur.gy * cur.gy);
    c.save();
    c.translate(CX + ix, CY + iy);
    c.scale(sx, sy);
    g = c.createRadialGradient(0, 0, R * 0.9, 0, 0, R * 1.14);
    g.addColorStop(0, 'rgba(10,4,3,.95)');
    g.addColorStop(0.45, 'rgba(10,4,3,.62)');
    g.addColorStop(1, 'rgba(10,4,3,0)');
    c.fillStyle = g;
    c.fillRect(-R * 1.2, -R * 1.2, R * 2.4, R * 2.4);
    c.drawImage(images.i0, -R, -R, 2 * R, 2 * R);
    c.globalAlpha = cl(cur.ht, 0, 1) * 0.9;
    c.drawImage(images.i1, -R, -R, 2 * R, 2 * R);
    c.globalAlpha = 1;
    /* dikey gözbebeği */
    const pw = R * cur.pw, ph = R * 0.62;
    const slit = (m) => {
      c.beginPath();
      for (const z of [1, -1]) {
        for (let i = 0; i <= 48; i++) {
          const v = (i / 24 - 1) * z;
          const a = z * pw * m * Math.pow(Math.max(0, 1 - v * v), 0.9) * (1 + 0.02 * Math.sin(v * 17 + z) + 0.012 * Math.sin(v * 41));
          c.lineTo(a, v * ph * (1 + (m - 1) * 0.15));
        }
      }
      c.closePath();
    };
    for (const [m, a] of [[1.3, 0.14], [1.18, 0.22], [1.09, 0.4], [1, 1]]) {
      c.fillStyle = `rgba(5,3,3,${a})`;
      slit(m);
      c.fill();
    }
    c.restore();
    /* kornea: yumuşak pencere yansıması, gözle birlikte az kayar */
    if (reflection === undefined) reflection = makeReflection();
    if (reflection) {
      c.save();
      c.translate(CX + 72 + ix * 0.5, Math.max(334 + iy * 0.4, lidY(XS[124], cc) + 50));
      c.globalCompositeOperation = 'screen';
      c.drawImage(reflection, REFL.x, REFL.y);
      c.restore();
    }
    /* kapak ve kenar gölgeleri */
    const line = (lower, o) => {
      c.beginPath();
      for (const q of XS) c.lineTo(q[0], (lower ? q[2] : lidY(q, cc)) + o);
    };
    for (let t = 64; t > 2; t -= 5) {
      c.strokeStyle = 'rgba(8,3,3,.10)';
      c.lineWidth = t * 1.5;
      line(false, 0);
      c.stroke();
    }
    for (let t = 22; t > 2; t -= 4) {
      c.strokeStyle = 'rgba(8,3,3,.11)';
      c.lineWidth = t * 1.6;
      line(true, 0);
      c.stroke();
    }
    g = c.createLinearGradient(X0, 0, X1, 0);
    g.addColorStop(0, 'rgba(12,4,4,.7)');
    g.addColorStop(0.16, 'rgba(12,4,4,0)');
    g.addColorStop(0.9, 'rgba(12,4,4,0)');
    g.addColorStop(1, 'rgba(12,4,4,.5)');
    c.fillStyle = g;
    c.fillRect(X0, 260, X1 - X0, 300);
    /* alt kapağın ıslak kenarı: geniş soluk + ince belirgin çizgi (bulanıklık yerine) */
    c.beginPath();
    for (const q of XS) if (q[0] > 600 && q[0] < 850) c.lineTo(q[0], q[2] - 6);
    c.strokeStyle = 'rgba(255,226,214,.12)';
    c.lineWidth = 4.5;
    c.stroke();
    c.strokeStyle = 'rgba(255,226,214,.22)';
    c.lineWidth = 2;
    c.stroke();
    /* göz kapağı: kapalı göz fotoğrafının sütunları, kapanma payı kadar katlanır */
    if (cc > 0.004) {
      for (let i = 0; i < XS.length - 1; i++) {
        const q = XS[i], h = q[2] - q[1], dh = lidY(q, cc) - q[1], sh = Math.max(1, h * (0.35 + (0.65 * dh) / (h || 1)));
        c.drawImage(images.lid, q[0] - 452, q[2] + 6 - 264 - sh, 2, sh, q[0], q[1] - 4, 2.7, dh + 4);
      }
      c.save();
      c.beginPath();
      for (const q of XS) c.lineTo(q[0], q[1] - 6);
      for (let i = XS.length - 1; i >= 0; i--) c.lineTo(XS[i][0], lidY(XS[i], cc));
      c.closePath();
      c.clip();
      for (let t = 26; t > 2; t -= 5) {
        c.strokeStyle = 'rgba(10,3,3,.12)';
        c.lineWidth = t * 1.5;
        c.beginPath();
        for (const q of XS) c.lineTo(q[0], q[1]);
        c.stroke();
      }
      c.restore();
      c.strokeStyle = 'rgba(12,4,4,.85)';
      c.lineWidth = 3.5;
      line(false, 1);
      c.stroke();
    }
    c.restore();
    placeSkin(G);
  }

  const ready = () => alive && cx && images && !document.hidden;

  function draw() {
    if (!ready()) return;
    need = false;
    if (active) drawFlat();
    else drawReal();
  }

  function step(t) {
    raf = 0;
    // Kare zaman damgası `last`ten eski olabilir; eksi süre yumuşatmayı ıraksatır.
    const dt = cl((t - last) / 1000 || 0.016, 0, 0.05);
    last = t;
    let moving = false;
    for (const k in to) {
      const target = k === 'o' && blinking ? 0 : to[k];
      const d = target - cur[k];
      if (Math.abs(d) > 0.002) {
        cur[k] += d * (1 - Math.exp(-dt * (k === 'o' && blinking ? 26 : SPEED[k])));
        moving = true;
      } else cur[k] = target;
    }
    if (blinking && cur.o < 0.06) {
      blinking = false;
      moving = true;
    }
    if (moving || need) draw();
    if (moving) kick();
  }

  // Yalnız hedef değişince çizer; hareket bitince rAF durur.
  function kick() {
    if (!ready()) return;
    if (still()) {
      Object.assign(cur, to);
      blinking = false;
      draw();
      return;
    }
    if (!raf) {
      if (performance.now() - last > 60) last = performance.now();
      raf = requestAnimationFrame(step);
    }
  }

  const redraw = () => {
    need = true;
    kick();
  };

  function blink() {
    if (!ready() || still()) return;
    blinking = true;
    kick();
  }

  function rest() {
    to.gx = to.gy = 0;
    kick();
  }

  function onPointer(e) {
    if (!follow || !ready()) return;
    const g = geo(), dx = e.clientX - g.r.left - g.ex, dy = e.clientY - g.r.top - g.ey;
    to.gx = cl((dx / (Math.abs(dx) + 260 * g.s + 60)) * 1.25, -1, 1);
    to.gy = cl((dy / (Math.abs(dy) + 90 * g.s + 34)) * 1.22, -1, 1);
    kick();
  }

  function onClick(e) {
    if (!ready()) return;
    const g = geo();
    if (Math.hypot(e.clientX - g.r.left - g.ex, (e.clientY - g.r.top - g.ey) * 2) < 222 * g.s) blink();
  }

  function onVisibility() {
    if (document.hidden) {
      cancelAnimationFrame(raf);
      raf = 0;
      blinking = false;
      cur.o = 1;
    } else redraw();
  }

  async function show(i) {
    want = i;
    const entries = Object.entries(NEEDS[i] ?? NEEDS[2]).map(([k, url]) => [k, load(url)]);
    if (!entries.every(([, e]) => e.done)) {
      try {
        await Promise.all(entries.map(([, e]) => e.promise));
      } catch {
        return;
      }
    }
    // Yeni görünüm hazır olana dek eskisi ekranda kalır.
    if (!alive || want !== i) return;
    const first = !images;
    images = Object.fromEntries(entries.map(([k, e]) => [k, e.img]));
    active = i;
    skinEl.src = HEAD[i];
    shown = i;
    if (first) Object.assign(cur, to);
    need = true;
    draw();
    kick();
  }

  onMount(() => {
    alive = true;
    try {
      cx = canvas.getContext('2d');
    } catch {
      cx = null;
    }
    const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(() => draw()) : null;
    observer?.observe(root);
    const page = document.documentElement;
    window.addEventListener('pointermove', onPointer, { passive: true });
    page.addEventListener('pointerleave', rest);
    document.addEventListener('visibilitychange', onVisibility);
    canvas.addEventListener('click', onClick);
    return () => {
      alive = false;
      cancelAnimationFrame(raf);
      observer?.disconnect();
      window.removeEventListener('pointermove', onPointer);
      page.removeEventListener('pointerleave', rest);
      document.removeEventListener('visibilitychange', onVisibility);
      canvas.removeEventListener('click', onClick);
    };
  });

  $effect(() => {
    const i = look;
    untrack(() => {
      if (cx) show(i);
    });
  });
  $effect(() => {
    if (!follow) untrack(rest);
  });
  $effect(() => {
    void light;
    untrack(redraw);
  });
  $effect(() => {
    const t = temp;
    untrack(() => {
      // Sıcaklık okunamıyorsa göz sakin tonda kalır.
      const h = t == null ? 0.2 : cl((t - 48) / 38, 0, 1);
      if (Math.abs(h - to.ht) > 0.05) {
        to.ht = h;
        to.pw = t == null ? 0.2 : 0.23 - 0.12 * h;
        kick();
      }
    });
  });
  $effect(() => {
    const k = blinkKey;
    untrack(() => {
      if (seenBlink !== undefined && k !== seenBlink) blink();
      seenBlink = k;
    });
  });
</script>

<div class="eye" class:on={shown >= 0} data-l={shown} bind:this={root} aria-hidden="true">
  <canvas bind:this={canvas}></canvas>
  <img bind:this={skinEl} alt="" decoding="sync" />
</div>

<style>
  .eye { position: absolute; inset: 0; overflow: hidden; visibility: hidden; }
  .eye.on { visibility: visible; }
  canvas { position: absolute; inset: 0; width: 100%; height: 100%; }
  img { position: absolute; max-width: none; pointer-events: none; }
  .eye[data-l='2'] { background: #121011; }
  .eye[data-l='2']::after {
    content: '';
    position: absolute;
    inset: 0;
    pointer-events: none;
    background: linear-gradient(90deg, #121011, transparent 14%, transparent 88%, #121011), linear-gradient(0deg, #121011, transparent 18%, transparent 90%, #121011);
  }
</style>

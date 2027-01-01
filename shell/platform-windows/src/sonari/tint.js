// Runs in the top frame of every page: tells Sonari the colour that Safari 27.2 gives its toolbar over
// the page, and tells it again whenever that changes.
//
// It is the colour of what is fixed at the page's top, when that has one, and otherwise the page's own:
// its body's background colour over its root's, whatever pictures or gradients they have as well. What
// the page shows under its top edge has no say in it, be it a photo, a canvas or a card: so the toolbar
// keeps its colour while the page is scrolled.
// Checked in the running Safari on a navy page: with a gradient on its body, a canvas at its top, a
// canvas fixed behind all of it, a header 10 px from the top, a fixed gradient, and scrolled, the
// toolbar is navy; under a fixed white header at 20% it is the two together.
//
// Pixels cannot be read here, so the computed background colours are. The watcher goes on after the
// page has loaded, so a theme switch or a script's recolour reaches the toolbar.
(() => {
  if (window.top !== window) return;
  const view = window.chrome && window.chrome.webview;
  if (!view) return;
  const send = view.postMessage.bind(view);

  const MAX_DIFFERENCE = 5.0;
  // Live 27.2 samples the top about 6 px below the viewport's top edge: a fixed header 5 px tall
  // leaves the body's colour in the band and one 6 px tall tints it.
  const SAMPLE_Y = 5.5;
  const FIXED_MIN_HEIGHT = 6;
  const REJECT_TAGS = new Set(['IMG', 'CANVAS', 'IFRAME', 'VIDEO', 'PICTURE', 'SVG', 'OBJECT', 'EMBED']);

  const parseColor = text => {
    if (!text) return null;
    const m = /^rgba?\(([^)]+)\)$/i.exec(text.trim());
    if (!m) return null;
    const parts = m[1].split(/[\s,\/]+/).filter(Boolean).map(Number);
    if (parts.length < 3 || parts.some(v => !Number.isFinite(v))) return null;
    const a = parts.length > 3 ? Math.max(0, Math.min(1, parts[3])) : 1;
    return [parts[0], parts[1], parts[2], a];
  };

  // sRGB 0..255 -> CIE Lab (D65 white).
  const toLab = rgb => {
    const lin = c => {
      const v = c / 255;
      return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
    };
    const [r, g, b] = [lin(rgb[0]), lin(rgb[1]), lin(rgb[2])];
    const x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    const y = 0.2126729 * r + 0.7151522 * g + 0.072175 * b;
    const z = (0.0193339 * r + 0.119192 * g + 0.9503041 * b) / 1.08883;
    const f = t => (t > 0.008856451679 ? Math.cbrt(t) : 7.787037037 * t + 16 / 116);
    const fx = f(x), fy = f(y), fz = f(z);
    return [116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)];
  };

  const difference = (a, b) => {
    const dl = a[0] - b[0], da = a[1] - b[1], db = a[2] - b[2];
    return Math.sqrt(dl * dl + da * da + db * db);
  };

  // A CSS gradient whose stops are all the same colour is a flat colour Safari samples from the
  // fixed header (s64 uniform blue, s74 uniform red); any real gradient has no single colour here.
  const uniformGradient = image => {
    if (!image || !/gradient\(/i.test(image)) return null;
    const stops = image.match(/rgba?\([^)]*\)/gi) || [];
    const colours = stops.map(parseColor).filter(Boolean);
    if (!colours.length) return null;
    const first = colours[0];
    if (colours.some(c => c[3] < 1 || difference(toLab(c), toLab(first)) > MAX_DIFFERENCE)) return null;
    return [first[0], first[1], first[2]];
  };

  // Safari's fixed-content path samples the top 2-px border strip of a fixed container
  // (fixedContainerSampleRect). A fixed header painted with a photo therefore tints with the
  // photo's top strip (s65: photo top sky -> 31,111,208); we render that strip with the CSS
  // cover/size/position rules into a small canvas and average it. Cached per URL+geometry; a
  // tainted or cross-origin image simply leaves the colour unknown (neutral), as before.
  const imageStrips = new Map();
  const stripAverage = (img, rect, cs) => {
    const w = img.naturalWidth, h = img.naturalHeight;
    if (!w || !h) return null;
    const rw = Math.max(1, rect.width), rh = Math.max(1, rect.height);
    const size = String(cs.backgroundSize || 'auto').trim().split(/\s+/);
    let sw = w, sh = h;
    if (size[0] === 'cover' || size[0] === 'contain') {
      const s = size[0] === 'cover' ? Math.max(rw / w, rh / h) : Math.min(rw / w, rh / h);
      sw = w * s;
      sh = h * s;
    } else if (size[0] && size[0] !== 'auto') {
      sw = size[0].endsWith('%') ? rw * parseFloat(size[0]) / 100 : parseFloat(size[0]);
      sh = !size[1] || size[1] === 'auto' ? h * (sw / w) : (size[1].endsWith('%') ? rh * parseFloat(size[1]) / 100 : parseFloat(size[1]));
    }
    const pos = String(cs.backgroundPosition || '0% 0%').trim().split(/\s+/);
    const place = (token, box, len) => {
      if (!token || token === 'left' || token === 'top') return 0;
      if (token === 'center') return (box - len) / 2;
      if (token === 'right' || token === 'bottom') return box - len;
      return token.endsWith('%') ? (box - len) * parseFloat(token) / 100 : parseFloat(token) || 0;
    };
    const px = place(pos[0], rw, sw);
    const py = place(pos[1], rh, sh);
    const cw = 160;
    const rows = Math.max(1, Math.ceil(2 * cw / rw));
    const ch = Math.max(rows, Math.ceil(rh * cw / rw));
    const canvas = document.createElement('canvas');
    canvas.width = cw;
    canvas.height = ch;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return null;
    ctx.drawImage(img, px * cw / rw, py * cw / rw, sw * cw / rw, sh * cw / rw);
    const data = ctx.getImageData(0, 0, cw, rows).data;
    let r = 0, g = 0, b = 0;
    const n = cw * rows;
    for (let i = 0; i < data.length; i += 4) {
      const a = data[i + 3] / 255;
      r += data[i] * a + 255 * (1 - a);
      g += data[i + 1] * a + 255 * (1 - a);
      b += data[i + 2] * a + 255 * (1 - a);
    }
    return [r / n, g / n, b / n];
  };
  const imageStrip = (root, cs) => {
    const m = /url\(["']?([^"')]+)["']?\)/i.exec(cs.backgroundImage || '');
    if (!m) return null;
    const rect = root.getBoundingClientRect().toJSON ? root.getBoundingClientRect().toJSON() : root.getBoundingClientRect();
    const key = m[1] + '|' + Math.round(rect.width) + 'x' + Math.round(rect.height) + '|' + (cs.backgroundSize || '') + '|' + (cs.backgroundPosition || '');
    const hit = imageStrips.get(key);
    if (hit) return hit.rgb;
    imageStrips.set(key, { rgb: null });
    const img = new Image();
    img.onload = () => {
      try {
        const rgb = stripAverage(img, rect, cs);
        imageStrips.set(key, { rgb });
        if (rgb) tell(true);
      } catch (_) {
        imageStrips.set(key, { rgb: null });
      }
    };
    img.onerror = () => imageStrips.set(key, { rgb: null });
    img.src = m[1];
    return null;
  };

  // While a menu or a dialog is open some pages (Radix UI, Headless UI, MUI) set
  // `body { pointer-events: none }`, and no point hits their header any more.
  const isModalLock = () => {
    try {
      const b = document.body;
      if (!b) return false;
      return getComputedStyle(b).pointerEvents === 'none';
    } catch (_) {
      return false;
    }
  };
  // `colour`, which may be seen through, on `under`.
  const over = ([r, g, b, a], under) => [r, g, b].map((c, n) => c * a + under[n] * (1 - a));

  // The page's own colour: its body's background on its root's, on what the engine paints for the
  // page's scheme under both.
  const own = () => {
    const root = document.documentElement;
    const schemes = String(getComputedStyle(root).colorScheme || '').split(/\s+/);
    const dark = schemes.includes('dark') && (!schemes.includes('light') || matchMedia('(prefers-color-scheme: dark)').matches);
    let colour = dark ? [18, 18, 18] : [255, 255, 255];
    for (const e of [root, document.body]) {
      const has = parseColor(getComputedStyle(e).backgroundColor);
      if (has) colour = over(has, colour);
    }
    return colour;
  };

  // The colour of the page of another origin or its own in an `<iframe>` fixed at the top.
  const frameColour = frame => {
    try {
      const page = frame.contentDocument;
      for (const e of [page.body, page.documentElement]) {
        const c = parseColor(page.defaultView.getComputedStyle(e).backgroundColor);
        if (c && c[3] >= 1) return c.slice(0, 3);
      }
    } catch (_) {}
    return null;
  };

  // What is fixed shows at one of its points: the backgrounds of `inside`, from what was hit out to the
  // fixed one, on the page's own colour. Null for a picture, which has no colour to be read.
  const fixedPoint = (inside, page) => {
    const layers = [];
    for (const [e, cs] of inside) {
      if (REJECT_TAGS.has(String(e.tagName).toUpperCase())) return null;
      const c = parseColor(cs.backgroundColor);
      const image = !!cs.backgroundImage && cs.backgroundImage !== 'none';
      const flat = image ? uniformGradient(cs.backgroundImage) : null;
      if (image && !flat && (!c || c[3] < 1)) return null;
      const layer = flat ? [...flat, 1] : c;
      if (layer && layer[3] > 0) layers.push(layer);
      if (layer && layer[3] >= 1) break;
    }
    return layers.reduceRight((under, layer) => over(layer, under), page);
  };

  // What is at `x` of the page's top. At its right end the engine's scroll bar, which shows for most of
  // a second when a page opens and at each turn of the wheel, answers as the root in place of what it
  // lies on: 15 points of the screen, so more of a page made smaller.
  const hitAt = (x, last) => {
    const hit = document.elementFromPoint(x, SAMPLE_Y);
    if (!last || hit !== document.documentElement) return hit;
    for (const inside of [16, 32, 64]) {
      const under = document.elementFromPoint(x - inside, SAMPLE_Y);
      if (under !== hit) return under;
    }
    return hit;
  };

  // What is fixed or sticky all along the page's top has the toolbar in its colour, seen through or
  // not, once it is 6 px tall. A bar's own background is its colour whatever lies on it (the lab's s63: a
  // blue header with a red card in its middle is blue). Of one that has none, it is what most of its
  // points show. A gradient or a canvas has none, and the page's own colour stays.
  const fixedTopColour = (frameWidth, page) => {
    const colours = [];
    for (let i = 0; i < 5; i++) {
      const inside = [];
      let root = null;
      for (let e = hitAt(Math.floor(frameWidth * i / 4), i === 4); e; e = e.parentElement) {
        if (e === document.documentElement || e === document.body) break;
        const cs = getComputedStyle(e);
        inside.push([e, cs]);
        if ((cs.position === 'fixed' || cs.position === 'sticky') && e.getBoundingClientRect().height >= FIXED_MIN_HEIGHT) {
          root = e;
          break;
        }
      }
      if (!root) return null;
      const cs = inside[inside.length - 1][1];
      if (root.tagName === 'IFRAME') {
        colours.push(frameColour(root));
        continue;
      }
      const c = parseColor(cs.backgroundColor);
      const bar = c && c[3] >= 1 ? c.slice(0, 3) : uniformGradient(cs.backgroundImage) || imageStrip(root, cs);
      colours.push(bar || fixedPoint(inside, page));
    }
    const labs = colours.map(c => c && toLab(c));
    const most = labs.findIndex(a => a && labs.filter(b => b && difference(a, b) <= MAX_DIFFERENCE).length >= 3);
    return most < 0 ? null : colours[most];
  };

  const read = () => {
    try {
      if (!document.documentElement || !document.body) return null;
      const width = Math.max(1, document.documentElement.clientWidth || innerWidth);
      const page = own();
      const [r, g, b] = (fixedTopColour(width - 1, page) || page).map(Math.round);
      return 'rgb(' + r + ', ' + g + ', ' + b + ')';
    } catch (_) {
      return null;
    }
  };

  window.__sonariTintRead = read;

  let last = null;
  let sent = false;
  let scheduled = 0;
  const tell = force => {
    // Keep the settled toolbar colour while a Radix/modal context menu locks `body` pointer-events
    // (otherwise `elementFromPoint` falls through to a `#000` `<html>`).
    if (!force && sent && isModalLock()) return;
    const now = read();
    if (!force && sent && now === last) return;
    last = now;
    sent = true;
    send({ sonari: 'tint', color: now });
  };
  // With the next frame when it said nothing for a while, and otherwise no more often than this: a
  // page that changes all the time is not read all the time.
  const EVERY = 50;
  let told = -EVERY;
  const soon = () => {
    if (scheduled) return;
    const wait = Math.max(0, EVERY - (performance.now() - told));
    scheduled = setTimeout(() => {
      scheduled = 0;
      told = performance.now();
      tell(false);
      follow();
    }, wait);
  };
  // While the page goes from one colour to another the toolbar goes with it, frame by frame, and
  // nothing is read any more once it is there.
  const LONGEST = 2000;
  let following = 0;
  const isTurning = () => {
    if (typeof document.getAnimations !== 'function' || !window.CSSTransition) return false;
    const hit = document.elementFromPoint(Math.floor(innerWidth / 2), SAMPLE_Y);
    return document.getAnimations().some(a => {
      const of = a instanceof CSSTransition && a.playState === 'running' && /^background/.test(a.transitionProperty) && a.effect && a.effect.target;
      return !!of && (of === document.documentElement || of === document.body || (!!hit && of.contains(hit)));
    });
  };
  const follow = () => {
    if (following || !isTurning()) return;
    const until = performance.now() + LONGEST;
    const next = () => {
      tell(false);
      following = performance.now() < until && isTurning() ? requestAnimationFrame(next) : 0;
      // The last step of it comes after it is said to be over.
      if (!following) requestAnimationFrame(() => tell(false));
    };
    following = requestAnimationFrame(next);
  };
  const watch = () => {
    try {
      const root = document.documentElement;
      if (!root) return;
      const mo = new MutationObserver(soon);
      mo.observe(root, {
        subtree: true,
        childList: true,
        attributes: true,
        attributeFilter: ['style', 'class', 'media'],
      });
      // Some pages recolour by stylesheet rule, pseudo-class or animation, with no attribute to
      // observe; a quiet poll catches those, and a colour change is only sent when it differs.
      setInterval(() => {
        if (!document.hidden) tell(false);
      }, 200);
      // Light or dark as the person just chose: told in the same frame the page changes in.
      matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => {
        tell(false);
        follow();
      });
      addEventListener('scroll', soon, { passive: true });
      addEventListener('resize', soon, { passive: true });
      addEventListener('load', () => tell(false));
      addEventListener('pageshow', () => tell(false));
      document.addEventListener('visibilitychange', () => {
        if (!document.hidden) tell(false);
      });
      tell(true);
    } catch (_) {}
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', watch, { once: true });
  } else {
    watch();
  }
})();

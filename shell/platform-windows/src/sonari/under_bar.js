// Runs in every page: tells Sonari how far down it is while it scrolls, for what went out at its top
// to be seen, blurred, through the toolbar (see `under_bar.rs`). Lengths are in the screen's pixels.
(() => {
  if (window.top !== window) return;
  const view = window.chrome && window.chrome.webview;
  if (!view) return;
  const send = view.postMessage.bind(view);
  const EVERY = 200;
  let looked = 0, rest = 0, head = null;

  const alpha = colour => {
    const parts = /^rgba?\(([^)]+)\)$/.exec(colour);
    if (!parts) return colour && colour !== 'transparent' ? 1 : 0;
    const all = parts[1].split(/[\s,/]+/);
    return all.length > 3 ? parseFloat(all[3]) : 1;
  };
  const filled = style => alpha(style.backgroundColor) > 0.95 || style.backgroundImage !== 'none';
  // Whether nothing under `part` is seen through it at the point it was found at.
  const covers = (part, found) => {
    if (part.matches('dialog[open]')) return true;
    if (found.some(e => part.contains(e) && (/^(img|video|canvas|iframe)$/.test(e.localName) || filled(getComputedStyle(e))))) return true;
    return ['::before', '::after'].some(name => {
      const style = getComputedStyle(part, name);
      return style.content !== 'none' && filled(style) && parseFloat(style.height) >= 1;
    });
  };
  // What stays at the top of the window as the page goes by: how tall it is, and whether it hides
  // what goes under it.
  const heading = () => {
    let tall = 0, solid = false;
    for (let turn = 0; turn < 3; turn++) {
      let end = tall;
      for (const at of [0.5, 0.15, 0.85]) {
        const found = document.elementsFromPoint(innerWidth * at, tall + 1);
        for (let e = found[0]; e; e = e.parentElement) {
          const style = getComputedStyle(e);
          if (style.position !== 'fixed' && style.position !== 'sticky') continue;
          const box = e.getBoundingClientRect();
          // What is under a sticky one that has not got there yet goes with it.
          if (box.width < innerWidth * 0.5 || style.position === 'sticky' && box.top > tall + 1) break;
          end = Math.max(end, box.bottom);
          solid = solid || turn === 0 && covers(e, found);
          break;
        }
        if (end > tall) break;
      }
      if (end <= tall) break;
      tall = end;
    }
    return { tall, solid };
  };
  // The page's own colour, behind all it shows.
  const back = () => {
    for (const e of [document.documentElement, document.body]) {
      const colour = e && getComputedStyle(e).backgroundColor;
      if (colour && alpha(colour) > 0.95) return colour;
    }
    for (let e = document.elementFromPoint(2, innerHeight / 2); e; e = e.parentElement) {
      const colour = getComputedStyle(e).backgroundColor;
      if (alpha(colour) > 0.95) return colour;
    }
    const looks = getComputedStyle(document.documentElement).colorScheme;
    return /dark/.test(looks) && (!/light/.test(looks) || matchMedia('(prefers-color-scheme: dark)').matches) ? '#121212' : '#ffffff';
  };
  const look = () => {
    const root = document.documentElement;
    if (!root) return;
    const { tall, solid } = heading();
    head = { head: Math.round(Math.min(tall, innerHeight) * devicePixelRatio), solid: solid || tall > innerHeight * 0.6, back: back(), wide: root.scrollWidth, bar: Math.max(0, Math.round((innerWidth - root.clientWidth) * devicePixelRatio)) };
  };
  const tell = still => {
    const now = performance.now();
    if (still || !head || now - looked > EVERY) {
      looked = now;
      look();
    }
    const pinched = !!window.visualViewport && visualViewport.scale > 1.01;
    send(Object.assign({ sonari: 'scroll', y: Math.round(scrollY * devicePixelRatio * 100) / 100, x: Math.round(scrollX * devicePixelRatio), still, pinched }, head));
  };
  const scrolled = event => {
    if (event.target !== document) return;
    tell(false);
    clearTimeout(rest);
    rest = setTimeout(tell, EVERY, true);
  };
  // Two fingers on the trackpad come as a wheel with Ctrl. What the page does not do with them, and
  // does not show larger for them, is Sonari's.
  const fingers = event => {
    if (!event.ctrlKey || window.visualViewport && visualViewport.scale > 1.01) return;
    setTimeout(() => event.defaultPrevented || send({ sonari: 'pinch', by: -event.deltaY / 100 }));
  };
  const listen = () => {
    document.addEventListener('scroll', scrolled, { capture: true, passive: true });
    addEventListener('wheel', fingers, { passive: true });
  };
  listen();
  // A document written anew forgets who listens to it (see `pointer.js`).
  new MutationObserver(listen).observe(document, { childList: true });
  // A new page begins at its top, and may go to where it was once it is there. One the engine kept
  // comes back as it was left.
  send({ sonari: 'scroll', y: 0, begun: true });
  addEventListener('load', () => setTimeout(tell, 0, true), { once: true });
  addEventListener('pageshow', event => {
    if (!event.persisted) return;
    send({ sonari: 'scroll', y: 0, begun: true });
    tell(true);
  });
})();

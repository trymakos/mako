// Runs in every page and frame: a player hides the pointer once the mouse has been still for a while,
// and the engine, which looks at the pointer only as it moves, does not tell. So for some seconds after
// the mouse stops here, or something begins, what is under it is looked at now and then, and Sonari is
// told whether it shows a cursor. After that nothing runs.
(() => {
  const view = window.chrome && window.chrome.webview;
  if (!view) return;
  const EVERY = 200;
  const FOR = 10000;
  let [x, y, here] = [0, 0, false];
  // When the mouse last moved or a key was pressed, and until when to look.
  let [busy, until, timer] = [0, 0, 0];
  let said = null;
  const look = () => {
    const now = performance.now();
    if (!here || now > until) {
      clearInterval(timer);
      timer = 0;
      return;
    }
    if (now - busy < EVERY) return;
    let at = document.elementFromPoint(x, y);
    while (at && at.shadowRoot) {
      const inner = at.shadowRoot.elementFromPoint(x, y);
      if (!inner || inner === at) break;
      at = inner;
    }
    // What is in a frame is for the frame to say.
    if (!at || at.localName === 'iframe' || at.localName === 'frame') return;
    const none = getComputedStyle(at).cursor === 'none';
    if (none === said) return;
    said = none;
    view.postMessage(none ? { sonari: 'cursor-none' } : { sonari: 'cursor' });
  };
  const watch = () => {
    if (!here) return;
    until = performance.now() + FOR;
    if (!timer) timer = setInterval(look, EVERY);
  };
  const moved = (event) => {
    if (!event.isTrusted) return;
    [x, y, here, busy, said] = [event.clientX, event.clientY, true, performance.now(), null];
    watch();
  };
  const left = (event) => {
    if (!event.relatedTarget) here = false;
  };
  const pressed = () => {
    busy = performance.now();
    watch();
  };
  const how = { capture: true, passive: true };
  const listen = () => {
    addEventListener('mousemove', moved, how);
    addEventListener('mouseout', left, how);
    addEventListener('keydown', pressed, how);
    for (const begins of ['mousedown', 'play', 'pause', 'fullscreenchange']) addEventListener(begins, watch, how);
  };
  listen();
  // A document written anew forgets who listens, as in the pointer's own script.
  new MutationObserver(listen).observe(document, { childList: true });
})();

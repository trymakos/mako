// Readies a page to be taken whole, and puts it back as it was (see `web_whole.rs`). In Sonari's own
// world; the page is out of sight meanwhile, behind a picture of it.
globalThis.sonariWhole ??= (() => {
    const wait = ms => new Promise(done => setTimeout(done, ms));
    /** What was changed has been drawn. */
    const drawn = () => Promise.race([wait(250), new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))]);
    const page = () => document.scrollingElement ?? document.documentElement;
    let from = null, stir = null, times = 0;
    /** The tallest sheet the engine prints on, in CSS pixels. */
    const SHEET = 19200;
    /** What was changed of the page's own, and how it was. */
    const pinned = [];

    const set = (el, name, value) => {
        pinned.push([el, name, el.style.getPropertyValue(name), el.style.getPropertyPriority(name)]);
        el.style.setProperty(name, value, 'important');
    };

    /** What scrolls in a page that itself does not, as in mail and chats: most of what is seen. */
    const inner = () => {
        let best = null, most = innerWidth * innerHeight * 0.4;
        for (const el of document.querySelectorAll('body *')) {
            if (el.scrollHeight <= el.clientHeight + 40 || el instanceof HTMLTextAreaElement) continue;
            const r = el.getBoundingClientRect();
            const seen = Math.max(Math.min(r.right, innerWidth) - Math.max(r.left, 0), 0) * Math.max(Math.min(r.bottom, innerHeight) - Math.max(r.top, 0), 0);
            if (seen > most && ['auto', 'scroll'].includes(getComputedStyle(el).overflowY)) [best, most] = [el, seen];
        }
        return best;
    };

    /** `el` is as tall as what is in it, and so is all it is in. */
    const unroll = el => {
        const tall = el.scrollHeight;
        for (let one = el; one; one = one.parentElement ?? one.getRootNode().host) {
            const { position } = getComputedStyle(one);
            if (position === 'fixed') set(one, 'position', 'absolute');
            if (position === 'fixed' || position === 'absolute') set(one, 'bottom', 'auto');
            set(one, 'height', 'auto');
            set(one, 'max-height', 'none');
            set(one, 'overflow-y', 'visible');
            set(one, 'contain', 'none');
        }
        set(el, 'flex', 'none');
        if (el.getBoundingClientRect().height < tall - 2) {
            set(el, 'box-sizing', 'border-box');
            set(el, 'height', `${tall}px`);
        }
    };

    /** On paper a height told in screens would be told in sheets, and the sheet is as tall as the page. */
    const pin = () => {
        for (const el of document.querySelectorAll('body, body *')) {
            if (!(el instanceof HTMLElement)) continue;
            const map = el.computedStyleMap();
            for (const name of ['height', 'min-height', 'max-height']) {
                const told = map.get(name);
                if (told?.unit !== 'px' || told.value < innerHeight * 0.2) continue;
                set(el, name, `${told.value}px`);
            }
        }
    };

    /** What stays in its place on the screen would be on every sheet: it is only where it is now. */
    const unfix = () => {
        for (const el of document.querySelectorAll('body *')) {
            if (getComputedStyle(el).position !== 'fixed') continue;
            const { left, top, width, height } = el.getBoundingClientRect();
            const all = { position: 'absolute', 'box-sizing': 'border-box', margin: '0', right: 'auto', bottom: 'auto', left: '0px', top: '0px', width: `${width}px`, height: `${height}px` };
            for (const name in all) set(el, name, all[name]);
            const now = el.getBoundingClientRect();
            set(el, 'left', `${left - now.left}px`);
            set(el, 'top', `${top - now.top}px`);
        }
    };

    /** The engine gives a picture of what stands still only after a second or so, and at once of what
     * moves: a strip nobody can see does, all down the page. */
    const stirred = (tall, into) => {
        stir = document.createElement('div');
        stir.style.cssText = `all:initial;position:absolute;left:0;top:0;width:1px;height:${tall}px;background:#000;opacity:.004;pointer-events:none`;
        into.append(stir);
        stir.animate([{ transform: 'none' }, { transform: 'translateX(1px)' }], { duration: 240, iterations: Infinity });
    };

    return {
        /** All that comes only as it is seen has come, for some seconds at most. How big the page is. */
        async ready(paper, sheets) {
            const mine = ++times, over = () => mine !== times;
            // The picture of it is on the screen by then.
            await wait(60);
            if (over()) return null;
            const it = page(), before = [it.scrollLeft, it.scrollTop], dense = devicePixelRatio;
            // With Reader open it is the article one means, and the page is under it. On sheets of paper
            // the article has a form of its own.
            const reader = globalThis.sonariReader, article = reader?.sheet();
            const own = !!article && !!sheets;
            const read = own ? null : reader?.whole(true) ?? null;
            const come = () => {
                const all = [...document.images, ...article?.querySelectorAll('img') ?? []].map(image => image.decode().catch(() => {}));
                return Promise.race([wait(4000), Promise.all([document.fonts.ready, ...all])]);
            };
            if (own) {
                await come();
                return over() ? null : { width: innerWidth, height: Math.max(article.offsetHeight, 1), dense, article: true };
            }
            const inside = !read && it.scrollHeight <= innerHeight + 2 ? inner() : null;
            const cut = [document.documentElement, document.body].some(el => el && ['hidden', 'clip'].includes(getComputedStyle(el).overflowX));
            const roll = inside ?? it, tall = roll.scrollHeight, step = inside ? roll.clientHeight : innerHeight;
            from = inside ? [roll, roll.scrollLeft, roll.scrollTop] : [it, ...before];
            for (const image of document.images) image.loading = 'eager';
            const until = performance.now() + 4000;
            for (let y = step; y < tall && performance.now() < until; y += step) {
                roll.scrollTo({ top: y, behavior: 'instant' });
                await drawn();
                await wait(30);
                if (over()) return null;
            }
            roll.scrollTo({ left: 0, top: 0, behavior: 'instant' });
            if (inside) unroll(inside);
            await come();
            if (over()) return null;
            const height = Math.max(it.scrollHeight, innerHeight), width = cut ? it.clientWidth : it.scrollWidth;
            if (!paper) stirred(height, read ?? document.documentElement);
            else if (!read) {
                pin();
                if (sheets || height > SHEET) unfix();
            }
            return { width, height, dense };
        },
        /** It is as it was, whether or not it was ready yet. */
        async back() {
            times += 1;
            stir?.remove();
            stir = null;
            for (const [el, name, value, how] of pinned.splice(0).reverse()) {
                if (value) el.style.setProperty(name, value, how);
                else el.style.removeProperty(name);
            }
            globalThis.sonariReader?.whole(false);
            from?.[0].scrollTo({ left: from[1], top: from[2], behavior: 'instant' });
            from = null;
            await drawn();
            await wait(40);
        },
    };
})()
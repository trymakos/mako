// Hiding items of a page: says what is under the pointer, by what name it is found again, and has it
// go in dust. Runs in Sonari's own world, and only while the person chooses (see `web_hide.rs`); the
// page hears nothing of the mouse meanwhile. Points come in the screen's pixels.
globalThis.sonariHide ??= (() => {
    const MAIN = 'main,[role=main],h1';
    const whole = el => el === document.documentElement || el === document.body;
    const box = el => el.getBoundingClientRect();
    const size = r => r.width * r.height;
    /** What is drawn over the page, in a corner of its own, and its parts. */
    let host = null, frame = null, shade = null;
    let still = false;
    /** What could be hidden under the pointer, the smallest first, and which of it is. */
    let chain = [], at = -1, under = null, point = null;
    /** What is about to go, and what went: with how to bring it back. */
    let going = null;
    const gone = [];

    const place = (x, y) => {
        const v = window.visualViewport, k = devicePixelRatio * (v?.scale ?? 1);
        return [x / k + (v?.offsetLeft ?? 0), y / k + (v?.offsetTop ?? 0)];
    };
    const floats = el => ['fixed', 'absolute', 'sticky'].includes(getComputedStyle(el).position);
    /** Whether `el` may go: anything there is to see, but not the page itself. */
    const may = el => {
        if (whole(el)) return false;
        const r = box(el);
        if (r.width < 2 || r.height < 2) return false;
        const long = Math.max(document.documentElement.scrollHeight, innerHeight);
        // What the page is about is not in the way of it.
        const all = r.height >= long * 0.7 && (r.width >= innerWidth * 0.5 || el.matches(MAIN) || el.querySelector(MAIN));
        return floats(el) || !all;
    };
    const parent = el => el.parentElement ?? el.getRootNode().host ?? null;
    /** The things `el` is in, each clearly larger than the one before. */
    const around = el => {
        const out = [];
        for (let one = el; one && !whole(one); one = parent(one)) {
            if (one.getRootNode() !== document || !may(one)) continue;
            const last = out.at(-1);
            // What only wraps another is the same to the eye: the wrapping goes, and its room with it.
            if (last && size(box(one)) <= size(box(last)) * 1.12) out[out.length - 1] = one;
            else out.push(one);
        }
        return out;
    };
    /** Which of `list` one means: not a word or a picture of a button, but the button. */
    const meant = list => {
        let n = 0;
        while (n + 1 < list.length) {
            const r = box(list[n]), next = size(box(list[n + 1]));
            const bit = r.width < 28 || r.height < 28 || getComputedStyle(list[n]).display.startsWith('inline');
            if (next <= size(r) * 1.35 || (bit && next <= 60000)) n += 1;
            else break;
        }
        return n;
    };

    const show = () => {
        const el = chain[at];
        if (!el || !frame) return hide();
        const r = box(el), edge = 3;
        const x = Math.max(r.left - 2, edge), y = Math.max(r.top - 2, edge);
        const w = Math.min(r.right + 2, innerWidth - edge) - x, h = Math.min(r.bottom + 2, innerHeight - edge) - y;
        if (w < 1 || h < 1) return hide();
        const fresh = frame.style.opacity !== '1';
        frame.style.transition = still || fresh ? 'opacity .12s' : 'transform .17s cubic-bezier(.2,.9,.25,1),width .17s cubic-bezier(.2,.9,.25,1),height .17s cubic-bezier(.2,.9,.25,1),opacity .12s';
        frame.style.transform = `translate(${x}px,${y}px)`;
        frame.style.width = `${w}px`;
        frame.style.height = `${h}px`;
        frame.style.opacity = '1';
    };
    const hide = now => {
        if (!frame) return;
        frame.style.transition = now ? 'none' : 'opacity .12s';
        frame.style.opacity = '0';
    };
    const look = again => {
        if (!point) return hide();
        const el = document.elementFromPoint(...point);
        if (el === under && !again) return;
        under = el;
        chain = el ? around(el) : [];
        at = chain.length ? meant(chain) : -1;
        show();
    };
    const moved = () => look(true);

    // ----- By what name it is found again -----

    const escape = CSS.escape;
    /** A name somebody gave, and not one that a tool makes anew with each version of the site. */
    const given = name => {
        if (name.length > 48 || /\d{4,}/.test(name)) return false;
        const last = name.split(/[-_]+/).at(-1);
        const mixed = (last.match(/[a-z][A-Z]|[A-Z]{2}[a-z]/g) ?? []).length > 1 && last.length <= 8;
        return !mixed && !(last.length >= 5 && /\d/.test(last) && /[a-z]/i.test(last));
    };
    /** How it is now, and not what it is. */
    const passing = /^(is-|has-)?(open|opened|active|show|shown|showing|visible|hidden|hover|focus\w*|selected|loaded|ready|in|animat\w*|fade\w*)$/i;
    const only = (css, el) => {
        try { const all = document.querySelectorAll(css); return all.length === 1 && all[0] === el; } catch { return false; }
    };
    const NAMES = ['data-testid', 'data-test-id', 'data-test', 'data-qa', 'data-component', 'data-name', 'aria-label', 'name', 'title', 'role'];
    /** A name of its own that `el` has in the page: `sure` when no other page gives it to something else. */
    const own = el => {
        const tag = escape(el.localName);
        if (el.id && given(el.id) && only(`#${escape(el.id)}`, el)) return { css: `#${escape(el.id)}`, sure: true };
        if (el.localName.includes('-') && only(tag, el)) return { css: tag, sure: false };
        for (const name of NAMES) {
            const value = el.getAttribute(name);
            const css = `${tag}[${name}=${JSON.stringify(value ?? '')}]`;
            if (value && value.length <= 80 && !/[\n\r\f]/.test(value) && only(css, el)) return { css, sure: false };
        }
        const classes = [...el.classList].filter(c => given(c) && !passing.test(c)).slice(0, 4).map(c => `.${escape(c)}`);
        for (const one of classes) if (only(tag + one, el)) return { css: tag + one, sure: false };
        const all = tag + classes.join('');
        return classes.length > 1 && only(all, el) ? { css: all, sure: false } : null;
    };
    const FRAME = 'nav,aside,header,footer,[role=navigation],[role=complementary],[role=banner],[role=contentinfo]';
    /** What `el` is in, or is, that a site has around all of its pages: its menu, or what floats over them. */
    const framed = el => {
        if (el.closest('main,[role=main],article')) return null;
        for (let one = el; one && !whole(one); one = one.parentElement) {
            const over = ['fixed', 'sticky'].includes(getComputedStyle(one).position) && size(box(one)) < innerWidth * innerHeight * 0.5;
            if ((over || one.matches(FRAME)) && !one.querySelector(MAIN)) return one;
        }
        return null;
    };
    const plain = value => value && value.length <= 300 && !/[\n\r\f{}]/.test(value);
    /** What tells `one` from any other: where it leads, what it is said to be or the picture it has. */
    const marks = one => {
        const out = [];
        const lead = one.getAttribute('href');
        if (one.localName === 'a' && plain(lead)) {
            const to = URL.parse(lead, document.baseURI);
            // To the site's first page, or to this one, is where many things lead.
            const away = to && /^https?:$/.test(to.protocol) && (to.origin !== location.origin || !['/', location.pathname].includes(to.pathname));
            const base = lead.split(/[?#]/)[0];
            const is = (how, end) => `[href${how}=${JSON.stringify(base + end)}]`;
            if (away && base) out.push(`:is(${is('', '')},${is('^', '?')},${is('^', '#')})`);
        }
        for (const name of [...NAMES.filter(name => name !== 'role'), 'alt']) {
            const value = one.getAttribute(name);
            if (plain(value) && value.trim().length > 2) out.push(`[${name}=${JSON.stringify(value)}]`);
        }
        const from = one.getAttribute('src')?.split(/[?#]/)[0];
        if (plain(from) && !/^(data|blob|about|javascript):/i.test(from)) out.push(`[src^=${JSON.stringify(from)}]`);
        return out;
    };
    /** A name for `el` by what is in it, which goes with it to every page. */
    const held = (el, frame) => {
        const all = size(box(el));
        let near = [[el, []]];
        for (let deep = 0, seen = 0; near.length && deep < 8 && seen < 300; deep += 1) {
            const next = [];
            for (const [one, way] of near) {
                seen += 1;
                const tag = escape(one.localName);
                // In a page's own text a link says little of what it is in, unless it is most of it.
                if (frame || size(box(one)) >= all * 0.4) {
                    for (const mark of marks(one)) {
                        const css = one === el ? tag + mark : `${escape(el.localName)}:has(> ${[...way, tag + mark].join(' > ')})`;
                        if (css.length < 900 && only(css, el)) return css;
                    }
                }
                for (const child of one.children) next.push([child, one === el ? [] : [...way, tag]]);
            }
            near = next;
        }
        return null;
    };
    const named = el => {
        const mine = own(el);
        if (mine) return { css: mine.css, page: null, one: !mine.sure };
        const frame = framed(el);
        const inside = held(el, frame);
        if (inside) return { css: inside, page: null, one: true };
        // Without one it is told by where it is, from the closest thing around it that has a name: in
        // every page when that is in what the site has around them all.
        const steps = [];
        for (let one = el; one && one !== document.documentElement; one = one.parentElement) {
            const from = one === el ? null : own(one) ?? (one === frame && only(escape(one.localName), one) ? { css: escape(one.localName) } : null);
            if (from) return { css: [from.css, ...steps].join(' > '), page: frame?.contains(one) ? null : location.pathname, one: true };
            const alike = [...(one.parentElement?.children ?? [])].filter(other => other.localName === one.localName);
            steps.unshift(one === document.body ? 'body' : `${escape(one.localName)}:nth-of-type(${alike.indexOf(one) + 1})`);
        }
        return { css: steps.join(' > '), page: location.pathname, one: true };
    };

    // ----- How it goes -----

    const put = (el, name, value) => {
        const was = [el.style.getPropertyValue(name), el.style.getPropertyPriority(name)];
        el.style.setProperty(name, value, 'important');
        return () => (was[0] ? el.style.setProperty(name, ...was) : el.style.removeProperty(name));
    };
    /** Whether it lies over the page and keeps it from scrolling. */
    const holds = (el, r) => floats(el) && r.width >= innerWidth * 0.6 && r.height >= innerHeight * 0.6
        && [document.documentElement, document.body].some(one => ['hidden', 'clip'].includes(getComputedStyle(one).overflowY));

    /** How far the dust goes past what it was, how long each of it takes to go, and the last to start. */
    const MARGIN = 90, LIFE = 480, LAST = 380;
    /** Where each bit is at `t`, worked out by the graphics card: one drawing for all of them. A bit
     * that has not started is what the picture has there, to the pixel. */
    const MOVES = `#version 300 es
        uniform vec2 room, size;
        uniform vec4 of;
        uniform float t, k;
        uniform int wide;
        out vec2 from;
        out float side, held;
        uint mixed(uint v) {
            uint s = v * 747796405u + 2891336453u;
            uint w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
            return (w >> 22u) ^ w;
        }
        void main() {
            uint n = uint(gl_VertexID) * 4u;
            vec4 any = vec4(mixed(n) >> 8, mixed(n + 1u) >> 8, mixed(n + 2u) >> 8, mixed(n + 3u) >> 8) / 16777216.0;
            from = vec2(gl_VertexID % wide, gl_VertexID / wide) * of.z;
            float p = clamp((t - from.x / size.x * 240.0 - any.x * 140.0) / ${LIFE}.0, 0.0, 1.0), e = p * p;
            side = of.z * (1.0 - p * 0.6);
            held = 1.0 - e;
            vec2 at = of.xy + from + side * 0.5;
            at += k * vec2((14.0 + any.y * 64.0) * e + sin(any.w * 6.0 + p * 5.0) * 5.0 * p, -(8.0 + any.z * 52.0) * e);
            gl_Position = p < 1.0 ? vec4(at.x / room.x * 2.0 - 1.0, 1.0 - at.y / room.y * 2.0, 0.0, 1.0) : vec4(2.0, 2.0, 0.0, 1.0);
            gl_PointSize = side;
        }`;
    const LOOKS = `#version 300 es
        precision highp float;
        uniform sampler2D picture;
        uniform vec4 of;
        uniform vec2 size;
        in vec2 from;
        in float side, held;
        out vec4 colour;
        void main() {
            vec2 at = from + gl_PointCoord * of.z;
            if (at.x > size.x || at.y > size.y) discard;
            colour = vec4(texture(picture, at / size).rgb * held, held);
        }`;
    /** What draws it, made as the choosing begins, for nothing to wait for it when something goes. */
    let ready = null;
    const drawer = () => {
        const canvas = document.createElement('canvas');
        canvas.width = canvas.height = 1;
        const gl = canvas.getContext('webgl2', { alpha: true, antialias: false, depth: false, failIfMajorPerformanceCaveat: true });
        if (!gl) return null;
        const program = gl.createProgram();
        for (const [kind, text] of [[gl.VERTEX_SHADER, MOVES], [gl.FRAGMENT_SHADER, LOOKS]]) {
            const shader = gl.createShader(kind);
            gl.shaderSource(shader, text);
            gl.compileShader(shader);
            gl.attachShader(program, shader);
        }
        gl.linkProgram(program);
        gl.useProgram(program);
        gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
        for (const [name, value] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) {
            gl.texParameteri(gl.TEXTURE_2D, name, value);
        }
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
        const spots = Object.fromEntries(['room', 'size', 'of', 't', 'k', 'wide'].map(name => [name, gl.getUniformLocation(program, name)]));
        // The card makes a program ready the first time it draws with it.
        gl.uniform1i(spots.wide, 1);
        gl.uniform2f(spots.size, 1, 1);
        gl.uniform2f(spots.room, 1, 1);
        gl.uniform4f(spots.of, 0, 0, 1, 0);
        gl.drawArrays(gl.POINTS, 0, 1);
        return { canvas, gl, spots, free: () => gl.getExtension('WEBGL_lose_context')?.loseContext() };
    };
    const frames = () => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));

    /** Lays `data`, a picture of the page, over what is at `r` as it is there. Gives what has it go,
     * for once that is out of the page: laying the page out again takes its time, and it is not to be
     * taken from what moves. */
    const dust = async (data, r) => {
        const text = atob(data), bytes = new Uint8Array(text.length);
        for (let n = 0; n < bytes.length; n++) bytes[n] = text.charCodeAt(n);
        const all = await createImageBitmap(new Blob([bytes]));
        const k = all.width / innerWidth;
        // In whole pixels of the picture, which are the screen's.
        const x = Math.max(Math.round(r.x * k), 0), y = Math.max(Math.round(r.y * k), 0);
        const w = Math.min(Math.round((r.x + r.w) * k), all.width) - x, h = Math.min(Math.round((r.y + r.h) * k), all.height) - y;
        if (w < 1 || h < 1 || !shade) return all.close();
        const own = ready ?? drawer();
        ready = null;
        const margin = own ? Math.round(MARGIN * k) : 0;
        const canvas = own?.canvas ?? document.createElement('canvas');
        canvas.width = w + margin * 2;
        canvas.height = h + margin * 2;
        canvas.style.cssText = `position:absolute;left:${(x - margin) / k}px;top:${(y - margin) / k}px;width:${canvas.width / k}px;height:${canvas.height / k}px`;
        if (!own) {
            // With no card to move it, it only fades.
            canvas.getContext('2d').drawImage(all, x, y, w, h, 0, 0, w, h);
            all.close();
            shade.append(canvas);
            return async () => {
                await frames();
                await canvas.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 260, easing: 'ease-out', fill: 'forwards' }).finished.catch(() => {});
                canvas.remove();
            };
        }
        const { gl, spots, free } = own;
        const picture = await createImageBitmap(all, x, y, w, h);
        all.close();
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, picture);
        picture.close();
        // As fine as dust, and no more of it than any card moves with ease.
        const step = Math.max(Math.round(3 * k), Math.ceil(Math.sqrt(w * h / 60000)));
        const wide = Math.ceil(w / step), many = wide * Math.ceil(h / step);
        gl.viewport(0, 0, canvas.width, canvas.height);
        gl.uniform2f(spots.room, canvas.width, canvas.height);
        gl.uniform2f(spots.size, w, h);
        gl.uniform4f(spots.of, margin, margin, step, 0);
        gl.uniform1f(spots.k, k);
        gl.uniform1i(spots.wide, wide);
        const draw = t => {
            gl.uniform1f(spots.t, t);
            gl.clear(gl.COLOR_BUFFER_BIT);
            gl.drawArrays(gl.POINTS, 0, many);
        };
        draw(0);
        shade?.append(canvas);
        return async () => {
            await frames();
            let began = 0;
            const move = now => {
                began ||= now;
                if (now - began < LAST + LIFE && canvas.isConnected) {
                    draw(now - began);
                    return requestAnimationFrame(move);
                }
                canvas.remove();
                // One is kept for the next.
                if (ready || !host) return free();
                canvas.width = canvas.height = 1;
                ready = own;
            };
            requestAnimationFrame(move);
        };
    };

    return {
        /** Begins to choose. `tint` is the colour it is marked in. */
        start(tint, calm) {
            still = calm || matchMedia('(prefers-reduced-motion: reduce)').matches;
            if (host) return true;
            host = document.createElement('div');
            host.popover = 'manual';
            host.style.cssText = 'all:initial;position:fixed;inset:0;width:auto;height:auto;margin:0;border:0;padding:0;background:none;overflow:hidden;pointer-events:none;z-index:2147483647';
            shade = host.attachShadow({ mode: 'closed' });
            frame = document.createElement('div');
            frame.style.cssText = `position:absolute;left:0;top:0;box-sizing:border-box;border-radius:9px;opacity:0;border:2px solid ${tint};background:color-mix(in srgb,${tint} 16%,transparent);box-shadow:0 0 0 1px rgb(255 255 255/.55),0 4px 18px rgb(0 0 0/.18)`;
            shade.append(frame);
            document.documentElement.append(host);
            // Over what the page itself has over everything.
            try { host.showPopover(); } catch {}
            addEventListener('scroll', moved, { capture: true, passive: true });
            addEventListener('resize', moved);
            if (!still) setTimeout(() => { if (host) ready ??= drawer(); }, 0);
            return true;
        },
        over(x, y) {
            point = place(x, y);
            look(false);
            return chain.length > 0;
        },
        leave() {
            point = under = null;
            chain = [];
            at = -1;
            hide();
        },
        /** What is around it, or back to what is in it. */
        step(out) {
            const next = at + (out ? 1 : -1);
            if (chain[next]) {
                at = next;
                show();
            }
        },
        /** What is marked is to go: by what name it is found again. */
        take() {
            const el = chain[at];
            if (!el?.isConnected) return null;
            const r = box(el);
            const x = Math.max(r.left, 0), y = Math.max(r.top, 0);
            going = { el, x, y, w: Math.min(r.right, innerWidth) - x, h: Math.min(r.bottom, innerHeight) - y, frees: holds(el, r) };
            hide(true);
            return { ...named(el), frees: going.frees, still: still || going.w < 1 || going.h < 1 };
        },
        /** It goes. `data` is a picture of the page with it, for the dust. */
        async go(data) {
            if (!going) return gone.length;
            const it = going;
            going = null;
            const go = data ? await dust(data, it).catch(() => {}) : null;
            const back = [put(it.el, 'display', 'none')];
            if (it.frees) back.push(put(document.documentElement, 'overflow', 'auto'), put(document.body, 'overflow', 'auto'));
            if (it.el.matches('dialog') && it.el.open) {
                const modal = it.el.matches(':modal');
                it.el.close();
                back.push(() => (modal ? it.el.showModal() : it.el.show()));
            }
            gone.push(back);
            look(true);
            go?.();
            return gone.length;
        },
        undo() {
            for (const back of (gone.pop() ?? []).reverse()) back();
            look(true);
            return gone.length;
        },
        /** Ends the choosing. What went stays gone when `keep`. */
        stop(keep) {
            removeEventListener('scroll', moved, { capture: true });
            removeEventListener('resize', moved);
            host?.remove();
            host = frame = shade = null;
            ready?.free();
            ready = null;
            this.leave();
            if (!keep) this.back();
        },
        /** All that went comes back. */
        back() {
            while (gone.length) for (const back of gone.pop().reverse()) back();
        },
    };
})()
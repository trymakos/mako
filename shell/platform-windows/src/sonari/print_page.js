// A page that asks to be printed gets Sonari's own sheet, which is the window's. What a frame asks for
// stays with the engine, the only one that can print a frame by itself. Before the page's own scripts.
(() => {
    if (window !== window.top || !window.chrome?.webview) return;
    const view = window.chrome.webview;
    const ask = () => view.postMessage({ sonari: "print" });
    let due = false;
    /** A page waits for its `print()`: what closes it right after does so once the sheet is gone. */
    let close;
    let waits = false;
    let closes = false;
    const print = function () {
        if (due) return;
        // `document.open` lets go of what listens.
        listen();
        if (!waits) {
            waits = true;
            close = window.close;
            window.close = () => { closes = true; };
        }
        if (document.readyState === "complete") return ask();
        // As in every browser, one still coming is printed once it is whole.
        due = true;
        addEventListener("load", () => {
            due = false;
            setTimeout(ask);
        }, { once: true });
    };
    Object.defineProperty(print, "name", { value: "print" });
    Object.defineProperty(window, "print", { value: print, writable: true, enumerable: true, configurable: true });

    // The engine tells the page that it is printed each time the sheet's preview is made. The page hears
    // it once as the sheet opens, and once as it closes.
    let on = false;
    let told = false;
    /** The engine is at it, and the sheet closed meanwhile. */
    let inside = false;
    let over = false;
    const hear = (event) => {
        if (!on) return;
        inside = event.type === "beforeprint";
        if (inside && !told) {
            told = true;
            return;
        }
        if (!inside && over) {
            on = told = over = false;
            return;
        }
        event.stopImmediatePropagation();
    };
    const begins = () => {
        on = true;
        told = over;
        over = false;
    };
    const ends = () => {
        if (inside) {
            over = true;
        } else {
            on = false;
            if (told) dispatchEvent(new Event("afterprint"));
            told = false;
        }
        if (!waits) return;
        window.close = close;
        if (closes) close.call(window);
        waits = closes = false;
    };
    const listen = () => {
        addEventListener("beforeprint", hear, true);
        addEventListener("afterprint", hear, true);
        addEventListener("sonari-print-begins", begins);
        addEventListener("sonari-print-ends", ends);
    };
    listen();

    // A window that the page opens, writes and prints in one go, as a receipt is, gets this script only
    // after that: until then its `print()` is the engine's. It waits, and so does a `close()` after it.
    const hold = (other) => {
        const engine = other.print;
        if (!Function.prototype.toString.call(engine).includes("[native code]")) return;
        const later = () => {
            const close = other.close;
            let closes = false;
            let tries = 0;
            const go = () => {
                const given = other.print !== later;
                if (!given && ++tries < 40) {
                    other.setTimeout(go, 50);
                    return;
                }
                other.close = close;
                if (given) other.print();
                else engine.call(other);
                if (closes) other.close();
            };
            other.close = () => { closes = true; };
            other.setTimeout(go);
        };
        other.print = later;
    };
    window.open = new Proxy(window.open, {
        apply(open, self, how) {
            const other = Reflect.apply(open, self, how);
            try {
                if (other && other !== window) hold(other);
            } catch {
                // It is another site's.
            }
            return other;
        },
    });
})();

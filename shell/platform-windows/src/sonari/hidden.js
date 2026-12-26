// Keeps out of sight, from a page's first moment, what the person hid in it (see `web_hide.rs`). With
// no `items` it takes back what it did before.
((site, items) => {
    if (self !== top || location.hostname !== site) return;
    try {
        const key = Symbol.for('sonari.hidden');
        window[key]?.();
        if (!items.length) return;
        const sheet = new CSSStyleSheet();
        const here = ({ css, page, one }) => {
            if (page && page !== location.pathname) return false;
            // In another page of the site several things may answer to a name that only one had.
            try { return !one || document.querySelectorAll(css).length < 2; } catch { return false; }
        };
        // A dialog out of sight would still hold the page as its own.
        const shut = event => {
            const it = event?.target ?? null;
            const open = it instanceof HTMLDialogElement ? [it] : event ? [] : document.querySelectorAll('dialog[open]');
            for (const dialog of open) if (dialog.matches(':modal') && getComputedStyle(dialog).display === 'none') dialog.close();
        };
        const write = () => {
            sheet.replaceSync(items.filter(here).map(({ css, frees }) =>
                `${css}{display:none!important}${frees ? `html:has(${css}),html:has(${css}) body{overflow:auto!important}` : ''}`).join('\n'));
            if (!document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
            shut();
        };
        write();
        const moments = [[window, 'DOMContentLoaded'], [window, 'load'], [window.navigation, 'currententrychange']];
        for (const [from, name] of moments) from?.addEventListener(name, write);
        document.addEventListener('toggle', shut, true);
        Object.defineProperty(window, key, {
            configurable: true,
            value: () => {
                for (const [from, name] of moments) from?.removeEventListener(name, write);
                document.removeEventListener('toggle', shut, true);
                document.adoptedStyleSheets = [...document.adoptedStyleSheets].filter(s => s !== sheet);
                delete window[key];
            },
        });
    } catch {}
})
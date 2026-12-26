// Closes the notices about cookies (see `web_consent.rs`): it refuses where a notice lets one, and
// puts the others out of sight. It never accepts, and leaves alone what asks for money.
((on) => {
    const key = Symbol.for('sonari.consent');
    window[key]?.back();
    if (!on || !/^https?:$/.test(location.protocol)) return;
    // The frames that the makers of these notices put them in.
    // A page that is only a notice, as Google has, is as one of those frames.
    const framed = self !== top || /^consent\./.test(location.hostname);
    if (framed && !/consent|cmp|gdpr|ccpa|privacy|cookie|truste|trustarc|sp_message|notice/i.test(location.href)) return;

    const plain = words => words.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim();
    const pairs = (firsts, seconds) => firsts.flatMap(first => seconds.map(second => `${first} ${second}`.trim()));
    const list = words => words.split('|');
    /** All that a button that refuses can say, whole. Never a part of what one says. */
    const refusals = () => new Set([
        ...pairs(list('reject|decline|deny|refuse|opt out of'), list('|all|cookies|all cookies|optional|optional cookies|all optional cookies|non essential|non essential cookies|all non essential|all non essential cookies|unnecessary cookies|additional cookies|and close|all and close')),
        ...pairs(list('|use|allow|accept|keep|only|use only|allow only|accept only|only allow|only accept'), list('necessary only|necessary cookies only|essential only|essential cookies only|strictly necessary only|strictly necessary cookies only|required only|required cookies only')),
        ...pairs(list('only|use only|allow only|accept only|only allow|only accept|accept|allow'), list('necessary|necessary cookies|essential|essential cookies|strictly necessary cookies|required cookies')),
        ...list('disagree|i disagree|disagree to all|do not accept|i do not accept|don t accept|do not consent|i do not consent|do not agree|i do not agree|continue without accepting|continue without agreeing|continue without consent|opt out|no|no thanks|no thank you'),
        ...pairs(list('rejeitar|recusar|negar|rejeito|recuso'), list('|tudo|todos|todos os cookies|cookies|os cookies|opcionais|cookies opcionais|os opcionais|nao essenciais|cookies nao essenciais|nao necessarios|cookies nao necessarios|e fechar|tudo e fechar')),
        ...pairs(list('so|somente|apenas|aceitar so|aceitar somente|aceitar apenas|usar somente|usar apenas|permitir somente|permitir apenas|manter apenas|aceitar'), list('necessarios|os necessarios|o necessario|essenciais|os essenciais|o essencial|cookies necessarios|os cookies necessarios|cookies essenciais|os cookies essenciais|cookies obrigatorios|obrigatorios|estritamente necessarios')),
        ...list('nao aceitar|nao aceito|nao concordo|discordo|discordar|continuar sem aceitar|prosseguir sem aceitar|nao|nao obrigado|nao obrigada'),
        ...pairs(list('rechazar|denegar|rechazo'), list('|todo|todas|todos|cookies|las cookies|todas las cookies|opcionales|cookies opcionales|las opcionales|no esenciales|no necesarias|y cerrar')),
        ...pairs(list('solo|aceptar solo|usar solo|permitir solo|solo aceptar|solo usar'), list('necesarias|las necesarias|lo necesario|esenciales|las esenciales|cookies necesarias|las cookies necesarias|cookies esenciales|las cookies esenciales|cookies tecnicas')),
        ...list('no aceptar|no acepto|continuar sin aceptar|seguir sin aceptar|no gracias|no estoy de acuerdo'),
        ...pairs(list('refuser|je refuse'), list('|tout|tous|les cookies|tous les cookies|et fermer|tout et fermer|et continuer|les cookies optionnels|les cookies non essentiels')),
        ...list('tout refuser|tous refuser|continuer sans accepter|poursuivre sans accepter|fermer sans accepter|non merci|cookies necessaires uniquement|uniquement les cookies necessaires|uniquement necessaires|cookies essentiels uniquement|uniquement les cookies essentiels|accepter uniquement les cookies necessaires|accepter uniquement les cookies essentiels|n accepter que les cookies necessaires|strictement necessaires uniquement'),
        ...pairs(list('|alle|alles|cookies|alle cookies|optionale|optionale cookies|nicht notwendige|nicht notwendige cookies|nicht erforderliche|einwilligung'), list('ablehnen|verweigern')),
        ...pairs(list('nur'), pairs(list('notwendige|notwendige cookies|erforderliche|erforderliche cookies|essenzielle|essenzielle cookies|essentielle|essentielle cookies|technisch notwendige|technisch notwendige cookies|technisch erforderliche cookies|unbedingt erforderliche cookies'), list('|akzeptieren|verwenden|zulassen|erlauben'))),
        ...list('nicht zustimmen|ich stimme nicht zu|nein|nein danke|weiter ohne einwilligung|ohne einwilligung fortfahren|ohne zustimmung fortfahren|ohne einwilligung weiter'),
        ...pairs(list('rifiuta|rifiutare|nega|rifiuto'), list('|tutto|tutti|cookie|i cookie|tutti i cookie|e chiudi|tutto e chiudi|cookie opzionali|non necessari|e continua')),
        ...pairs(list('solo|accetta solo|usa solo|consenti solo'), list('necessari|i necessari|essenziali|gli essenziali|tecnici|i tecnici|cookie necessari|i cookie necessari|cookie essenziali|i cookie essenziali|cookie tecnici|i cookie tecnici')),
        ...list('non accettare|non accetto|continua senza accettare|continuare senza accettare|prosegui senza accettare|chiudi e rifiuta|no grazie'),
        ...list('weigeren|alles weigeren|alle weigeren|cookies weigeren|alle cookies weigeren|afwijzen|alles afwijzen|alleen noodzakelijk|alleen noodzakelijke cookies|alleen functionele cookies|doorgaan zonder accepteren|nee bedankt'),
    ]);
    let known = null;
    const refuses = said => (known ??= refusals()).has(said);
    /** What a button that accepts says: one that does is not pressed, wherever it is found. */
    const YES = /\b(accept|agree|allow|consent|enable|ok|okay|got it|understood|understand|i m fine|continue|proceed|aceit|concord|entend|permit|prosseg|continu|ciente|estou de acordo|acept|acuerdo|vale|accord|j ai compris|akzept|zustimm|einverstanden|verstanden|erlauben|zulassen|accett|consent|ho capito|chiudi|accepteer|akkoord|fechar|close|dismiss|cerrar|fermer|schliessen)/;
    const COOKIES = /cookie|\bl\.?g\.?p\.?d\b|\bg\.?d\.?p\.?r\b|\br\.?g\.?p\.?d\b|dsgvo/i;
    /** What a notice speaks of besides them: a shop's biscuits are no notice. */
    const NOTICE = /privac|datenschutz|confidentialit|riservatezza|consen|einwillig|partner|parceir|socios|experi|erfahrung|esperienza|\b(we|site|website) use|utiliza|usamos|utilizamos|nous utilis|utilise|verwende|nutz|utilizz|usiamo|gebruik|naveg|browsing|navigation|terms|termos|polic|pol[ií]tica|richtlinie/i;
    /** One that has to be paid for is the person's to answer. */
    const MONEY = /subscri|assine\b|assinar|assinatura|assinante|suscr[ií]b|suscripci|abonn|abbonat|abbonament|\bpur\b|contentpass|[€£$]\s?\d|\d\s?(€|£|euros?\b)|r\$\s?\d/i;
    /** A question about one's age is the person's too: "no" is an answer to it. */
    const AGE = /\b(1[68]|21)\b.{0,24}(anos|years|años|jahre|ans\b|anni|or older)|\+\s?18|18\s?\+|maior(es)? de|mayor(es)? de|of age|maggiorenn|volljährig|majeur/i;

    /**
     * The makers most sites have theirs from: what is on the screen, what refuses in it, and what
     * their own script has for that. Each by an id or a class, which cost next to nothing to look for.
     */
    const MAKERS = [
        ['#onetrust-banner-sdk', '#onetrust-reject-all-handler,.ot-bnr-reject-all-handler', () => OneTrust.RejectAll(), '.onetrust-pc-dark-filter'],
        ['#CybotCookiebotDialog', '#CybotCookiebotDialogBodyButtonDecline,#CybotCookiebotDialogBodyLevelButtonLevelOptinDeclineAll', () => { Cookiebot.submitCustomConsent(false, false, false); Cookiebot.hide(); }, '#CybotCookiebotDialogBodyUnderlay'],
        ['#didomi-host', '#didomi-notice-disagree-button,.didomi-continue-without-agreeing', () => Didomi.setUserDisagreeToAll()],
        ['#usercentrics-root', '[data-testid="uc-deny-all-button"]', () => UC_UI.denyAllConsents().then(() => UC_UI.closeCMP())],
        ['#usercentrics-cmp-ui', '#deny,[data-action-type="deny"]', () => __ucCmp.denyAllConsents().then(() => __ucCmp.closeCmp())],
        ['#cmpbox', '.cmpboxbtnno', () => __cmp('setConsent', 0), '#cmpbox2'],
        ['#cmpwrapper', '.cmpboxbtnno', () => __cmp('setConsent', 0)],
        ['.qc-cmp2-container', ''],
        ['.fc-consent-root', '.fc-cta-do-not-consent'],
        ['#truste-consent-track', '#truste-consent-required'],
        ['#consent_blackbar', '#truste-consent-required'],
        ['.osano-cm-dialog', '.osano-cm-denyAll,.osano-cm-button--type_denyAll'],
        ['.cc-window', '.cc-deny'],
        ['.cky-consent-container', '.cky-btn-reject', null, '.cky-overlay'],
        ['#cookie-law-info-bar', '#cookie_action_close_header_reject,.wt-cli-reject-btn'],
        ['#cookie-notice', '#cn-refuse-cookie'],
        ['#cmplz-cookiebanner-container', '.cmplz-deny'],
        ['#BorlabsCookieBox', '._brlbs-refuse-btn a,.brlbs-btn-accept-only-essential'],
        ['.klaro', '.cn-decline,.cm-btn-decline'],
        ['#iubenda-cs-banner', '.iubenda-cs-reject-btn'],
        ['#axeptio_overlay', '#axeptio_btn_dismiss'],
        ['#tarteaucitronAlertBig', '#tarteaucitronAllDenied2'],
        ['.cookiefirst-root', '[data-cookiefirst-action="reject"]'],
        ['#termly-code-snippet-support', '[data-tid="banner-decline"]'],
        ['#hs-eu-cookie-confirmation', '#hs-eu-decline-button'],
        ['#shopify-pc__banner', '#shopify-pc__banner__btn-decline'],
        ['#moove_gdpr_cookie_info_bar', '.moove-gdpr-infobar-reject-btn'],
        ['#ccm-widget', '.ccm--decline-cookies'],
        ['#sliding-popup', '.decline-button'],
        ['#coiOverlay', '#declineButton'],
        ['#_evidon_banner', '#_evidon-decline-button'],
        ['#ccc', '#ccc-reject-settings,.ccc-reject-button'],
        ['#cc-main', '[data-role="necessary"]'],
        ['.trustarc-banner-container', '.trustarc-decline-btn'],
    ].map(([box, no, own, behind]) => ({ box, no, own, behind, seen: 0, tried: false, gone: false }));
    /** Its notice is in a frame, which refuses by itself. */
    const FRAME = 'div[id^="sp_message_container_"]';

    /** What asks something over the page, and what sites call these notices. */
    const ASKS = 'dialog[open],[role=dialog],[role=alertdialog],[aria-modal=true]';
    const NAMED = [ASKS, ...list('cookie|consent|gdpr|lgpd|rgpd').flatMap(name => [`div[id*="${name}" i]`, `div[class*="${name}" i]`, `section[class*="${name}" i]`])].join();

    const WATCHED = 30000, EVERY = 200;
    const now = () => performance.now();
    const rules = new Set(), away = [], sheet = new CSSStyleSheet();
    let done = null, over = false, wait = 0, last = 0, began = 0, veiled = !framed;

    const dress = () => {
        const boxes = MAKERS.map(maker => maker.box);
        const veil = veiled && !over ? [`${boxes},${FRAME}{opacity:0!important;pointer-events:none!important}`] : [];
        sheet.replaceSync([...veil, ...rules].join('\n'));
        if (!document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    };
    const at = name => (name[0] === '#' ? document.getElementById(name.slice(1)) : document.getElementsByClassName(name.slice(1))[0]) ?? null;
    /** What a notice is made of, with what is in the shadow of its own elements. */
    const inside = function* (root) {
        for (const el of root.querySelectorAll('*')) {
            yield el;
            if (el.shadowRoot) yield* inside(el.shadowRoot);
        }
    };
    const all = box => [...(box.shadowRoot ? inside(box.shadowRoot) : []), ...inside(box)];
    const says = el => plain((el instanceof HTMLInputElement ? el.value : el.innerText) || el.getAttribute('aria-label') || el.title || '');
    const words = box => all(box).reduce((told, el) => told + (el.shadowRoot ? el.shadowRoot.textContent : ''), box.innerText || box.textContent || '') + (box.shadowRoot?.textContent ?? '');
    const shown = el => { const { width, height } = el.getBoundingClientRect(); return width > 0 && height > 0 && getComputedStyle(el).visibility !== 'hidden'; };
    /** Whether a press on `el` stays on this page. */
    const stays = el => {
        const link = el.closest('a[href]');
        return !link || /^(#|javascript:)/i.test(link.getAttribute('href')) || link.href.split('#')[0] === location.href.split('#')[0];
    };
    const presses = el => el.matches('button,a,input[type=button],input[type=submit],[role=button],[onclick]') || getComputedStyle(el).cursor === 'pointer';
    const buttons = box => all(box).filter(el => el.childElementCount < 5 && !/^(SCRIPT|STYLE|SVG|PATH|OPTION)$/i.test(el.tagName) && (el.textContent.length < 90 || el.shadowRoot) && shown(el) && presses(el));

    /** What refuses in `box`: what its maker calls so, if it does not say that it accepts, or what says so itself. */
    const refusal = (box, no) => {
        const named = no ? all(box).find(el => el.matches(no) && shown(el)) : null;
        if (named) { const said = says(named); if (refuses(said) || !YES.test(said)) return named; }
        return buttons(box).find(el => refuses(says(el)) && stays(el)) ?? null;
    };

    /** The page rolls again, where the notice held it. */
    const free = () => {
        const page = document.scrollingElement ?? document.documentElement;
        for (const el of [document.documentElement, document.body]) {
            if (!el) continue;
            const { overflowY, position } = getComputedStyle(el), name = el === document.body ? 'body' : 'html';
            if (/hidden|clip/.test(overflowY) && page.scrollHeight > innerHeight + 8) rules.add(`${name}{overflow:auto!important}`);
            if (position === 'fixed') rules.add(`${name}{position:static!important}`);
        }
        for (const el of document.querySelectorAll('body > [inert]')) { el.inert = false; away.push(() => { el.inert = true; }); }
    };
    const hide = el => {
        if (el instanceof HTMLDialogElement && el.open) { el.close(); return; }
        const before = [el.style.getPropertyValue('display'), el.style.getPropertyPriority('display')];
        el.style.setProperty('display', 'none', 'important');
        away.push(() => el.style.setProperty('display', ...before));
    };
    /** What only darkened the page behind a notice. */
    const uncover = () => {
        for (let n = 0; n < 2; n++) {
            const el = document.elementFromPoint(innerWidth / 2, innerHeight / 2);
            if (!el || el === document.body || el === document.documentElement) return;
            const { width, height } = el.getBoundingClientRect(), { position } = getComputedStyle(el);
            if (position !== 'fixed' || width < innerWidth * 0.95 || height < innerHeight * 0.95 || el.innerText.trim() || el.querySelector('img,video,canvas,iframe,input')) return;
            hide(el);
        }
    };
    const end = how => {
        if (done !== 'refused') done = how;
        dress();
        if (how === 'hidden') { uncover(); free(); dress(); }
        // What comes later was asked for.
        setTimeout(stop, 2500);
    };

    /** Asks the notice of `maker` to go: with its button, or with what its own script has for it. */
    const makers = () => {
        for (const maker of MAKERS) {
            if (maker.gone) continue;
            const box = at(maker.box), there = box && all(box).some(shown);
            if (maker.tried) {
                // It went by itself, as it does once answered; or it stays, and is only hidden.
                const late = now() - maker.tried > 1500;
                if (there && !late) { again(300); continue; }
                maker.gone = true;
                if (there) rules.add(`${maker.box}${maker.behind ? `,${maker.behind}` : ''}{display:none!important}`);
                end(maker.pressed ? 'refused' : 'hidden');
                continue;
            }
            if (!there) continue;
            maker.seen ||= now();
            const text = words(box);
            if (MONEY.test(text)) { maker.gone = true; veiled = false; dress(); continue; }
            const no = refusal(box, maker.no);
            if (no) { maker.tried = now(); maker.pressed = true; no.click(); again(300); continue; }
            // What refuses may come a moment after the words.
            if (now() - maker.seen < 700) { again(300); continue; }
            maker.tried = now();
            try { if (maker.own) { maker.own()?.catch?.(() => {}); maker.pressed = true; } } catch {}
            again(300);
        }
    };

    /** A notice of the site's own: what lies over the page where they are put. */
    const theirs = () => {
        const w = innerWidth, h = innerHeight;
        const points = [[w / 2, h / 2], [w / 2, h - 24], [w * 0.14, h - 48], [w * 0.86, h - 48], [w / 2, h - 90], [w / 2, 20], [w * 0.86, 60]];
        const met = new Set();
        // A small one may be anywhere, and says what it is.
        const called = [...document.querySelectorAll(NAMED)].slice(0, 40).filter(shown);
        for (const from of [...points.map(([x, y]) => document.elementFromPoint(x, y)), ...called]) {
            let box = null;
            for (let el = from; el && el !== document.body && el !== document.documentElement; el = el.parentElement ?? el.getRootNode().host) {
                if (el.matches(ASKS) || /fixed|sticky/.test(getComputedStyle(el).position)) box = el;
            }
            if (box && !box.matches('header,nav')) met.add(box);
        }
        for (const box of met) {
            const text = words(box);
            if (text.length > 6000 || !COOKIES.test(text) || !NOTICE.test(text) || MONEY.test(text) || AGE.test(text)) continue;
            // One that is written in is about something more.
            if (pressed.has(box) || all(box).some(el => el.matches('input[type=text],input[type=email],input[type=password],input[type=search],input:not([type]),textarea'))) continue;
            const no = refusal(box, '');
            if (no) {
                pressed.add(box);
                no.click();
                setTimeout(() => { if (over) return; if (box.isConnected && shown(box)) hide(box); end('refused'); }, 700);
                return;
            }
            // It only tells, or only lets one accept.
            const only = text.length < 1800 && buttons(box).some(el => YES.test(says(el)) || !says(el));
            if (!only) continue;
            const first = seen.get(box) ?? now();
            seen.set(box, first);
            if (now() - first < 500) { again(500); continue; }
            hide(box);
            end('hidden');
        }
    };
    const seen = new WeakMap(), pressed = new WeakSet();

    /** A frame that is all a notice: the page it is in cannot look into it. */
    const frame = () => {
        const body = document.body, text = body?.innerText ?? '';
        if (!body || !COOKIES.test(text) || MONEY.test(text)) return;
        const no = refusal(body, '.sp_choice_type_13,.sp_choice_type_REJECT_ALL,.rejectAll');
        if (no) { no.click(); stop(); }
    };
    const frames = () => {
        const box = veiled && document.querySelector(FRAME);
        if (!box || !shown(box)) return;
        seen.has(box) || seen.set(box, now());
        // Not answered by then, it is the person's.
        if (now() - seen.get(box) > 4000) { veiled = false; dress(); }
    };

    const look = () => {
        wait = 0;
        if (over) return;
        last = now();
        try { if (framed) frame(); else { makers(); frames(); theirs(); } } catch {}
        if (began && now() - began > WATCHED) stop();
    };
    const again = (after = 0) => { if (!over && !wait) wait = setTimeout(look, Math.max(after, last + EVERY - now(), 0)); };
    const watch = new MutationObserver(() => again(40));
    const stop = () => {
        if (over) return;
        over = true;
        clearTimeout(wait);
        watch.disconnect();
        removeEventListener('click', asked, true);
        try { dress(); } catch {}
    };
    /** The person asked for the notice themself: from then on it is theirs. */
    const asked = event => {
        if (!event.isTrusted) return;
        const el = event.composedPath()[0]?.closest?.('a,button,[role=button],[onclick]');
        const said = el ? `${el.innerText} ${el.getAttribute('aria-label') ?? ''}` : '';
        if (COOKIES.test(said) || /privacy (settings|choices|preferences)|consent|privacidade|privacidad/i.test(said)) { rules.clear(); stop(); }
    };
    const start = () => {
        if (began) return;
        began = now();
        watch.observe(document.documentElement, { childList: true, subtree: true });
        // What was there from the start and is only shown later changes nothing that is watched.
        for (const after of [0, 400, 1000, 2000, 3500, 6000, 10000, 16000, WATCHED + 100]) setTimeout(() => again(), after);
    };

    try {
        if (!framed) dress();
        addEventListener('click', asked, true);
        if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start, { once: true });
        else start();
        Object.defineProperty(window, key, {
            configurable: true,
            value: {
                get done() { return done; },
                back() {
                    stop();
                    for (const put of away.splice(0)) put();
                    document.adoptedStyleSheets = [...document.adoptedStyleSheets].filter(s => s !== sheet);
                    delete window[key];
                },
            },
        });
    } catch {}
})

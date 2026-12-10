const { randomUUID } = require('node:crypto');
const readline = require('node:readline');
const { chromium } = require('playwright-core');

let context;
let page;
let grant;
let approvedDestination;
let targets = new Map();
// Konsola i błędy strony od ostatniego otwarcia karty (pierścień 200 wpisów), okna dialogowe są odrzucane i notowane.
let consoleLog = [];
// Wartości wpisane z sejfu poświadczeń (host oznacza je `secret: true`): nie wracają w odczycie pól, a do pola hasła wolno wpisać tylko taką wartość.
const secretValues = new Set();
function note(type, text) {
  consoleLog.push({ type, text: String(text).replace(/\s+/g, ' ').slice(0, 400), at: new Date().toISOString().slice(11, 19) });
  if (consoleLog.length > 200) consoleLog.shift();
}
function wire(candidate) {
  candidate.on('console', message => note(message.type(), message.text()));
  candidate.on('pageerror', error => note('pageerror', error.message));
  candidate.on('dialog', dialog => { note('dialog', `${dialog.type()}: ${dialog.message()}`); void dialog.dismiss().catch(() => {}); });
  candidate.on('crash', () => { note('crash', 'Karta przestała odpowiadać'); if (page === candidate) page = undefined; });
}
const input = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });

function webUrl(value) {
  const url = new URL(value);
  if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password || url.hostname.includes(',')) {
    throw new Error('Podaj adres HTTP lub HTTPS bez danych logowania.');
  }
  return url;
}

async function revoke() {
  grant = undefined;
  secretValues.clear();
  approvedDestination = undefined;
  const previous = targets;
  targets = new Map();
  await Promise.allSettled([...previous.values()].map(target => target.handle.dispose()));
}

async function open(rawUrl) {
  await revoke();
  consoleLog = [];
  if (/^https?:\/\/[^/?#]*,/i.test(rawUrl)) throw new Error('W nazwie hosta użyj kropki, np. https://wp.pl.');
  let url;
  try { url = webUrl(rawUrl); }
  catch { throw new Error('Podaj poprawny adres HTTP lub HTTPS bez danych logowania.'); }
  if (!context) {
    // Windows: tylko Edge. Linux: Edge, a gdy go brak, Google Chrome.
    const channels = process.platform === 'win32' ? ['msedge'] : ['msedge', 'chrome'];
    for (const channel of channels) {
      try {
        context = await chromium.launchPersistentContext(process.argv[2], {
          channel,
          headless: process.env.QUAESTOR_BROWSER_HEADLESS === '1',
          chromiumSandbox: true,
          serviceWorkers: 'block',
          acceptDownloads: false,
          timeout: 12000,
        });
        break;
      } catch {}
    }
    if (!context) {
      throw new Error(process.platform === 'win32'
        ? 'Nie można uruchomić Microsoft Edge. Sprawdź instalację i zamknij inne okno profilu aplikacji.'
        : 'Nie można uruchomić Microsoft Edge ani Google Chrome. Zainstaluj jedną z nich i zamknij inne okno profilu aplikacji.');
    }
    context.on('close', () => { context = undefined; page = undefined; void revoke(); });
    context.on('page', wire);
    for (const existing of context.pages()) wire(existing);
    await context.route('**/*', async route => {
      if (grant && route.request().isNavigationRequest()) {
        let top = true;
        try { top = !route.request().frame().parentFrame(); } catch {}
        if (top && new URL(route.request().url()).origin !== grant.origin) {
          if (!approvedDestination || route.request().url() !== approvedDestination) return route.abort();
          approvedDestination = undefined;
        }
      }
      return route.continue();
    });
  }
  if (!page || page.isClosed()) page = context.pages()[0] ?? await context.newPage();
  await page.bringToFront();
  try {
    await page.goto(url.href, { waitUntil: 'domcontentloaded', timeout: 12000 });
  } catch {
    throw new Error('Przeglądarka jest otwarta, ale strona nie wczytała się w limicie czasu.');
  }
  return null;
}

function currentUrl() {
  if (!page || page.isClosed()) throw new Error('Otwórz kartę z panelu przeglądarki.');
  return webUrl(page.url());
}

function scoped(token) {
  const url = currentUrl();
  if (!grant || grant.token !== token || grant.origin !== url.origin) {
    throw new Error('Karta nie jest już udostępniona dla tej domeny.');
  }
  return url;
}

async function share(token) {
  await revoke();
  const url = currentUrl();
  grant = { token, origin: url.origin };
  return { origin: url.origin };
}

// Tekst widoczny na stronie: przechodzi też przez otwarte shadow DOM; liczony w kontekście strony albo ramki.
function extractText(limit) {
  const skip = 'script,style,noscript,template,input,textarea,select,option,[contenteditable],[hidden],[aria-hidden="true"]';
  let text = '';
  let truncated = false;
  let visited = 0;
  const visit = root => {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode())) {
      if (truncated) return;
      if (++visited > 15_000) { truncated = true; return; }
      if (node.nodeType === Node.ELEMENT_NODE) { if (node.shadowRoot) visit(node.shadowRoot); continue; }
      const element = node.parentElement;
      if (!element || element.closest(skip)) continue;
      const value = node.textContent.slice(0, limit).replace(/\s+/g, ' ').trim();
      if (!value || !element.getClientRects().length ||
          !element.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true, contentVisibilityAuto: true })) continue;
      const room = limit - text.length;
      if (text) text += '\n';
      text += value.slice(0, Math.max(0, room - 1));
      if (value.length >= room || text.length >= limit) { truncated = true; return; }
    }
  };
  visit(document.body ?? document.documentElement);
  return { title: document.title.slice(0, 160), text, truncated };
}

async function read(token) {
  const initial = token ? scoped(token) : currentUrl();
  const limit = 10_000;
  const snapshot = await page.evaluate(extractText, limit);
  // Ramki z tej samej domeny dokładają swój tekst (osadzone panele, formularze logowania); ramki z innych domen pomijamy.
  for (const frame of page.frames()) {
    if (frame === page.mainFrame() || snapshot.text.length >= limit) continue;
    let origin = '';
    try { origin = new URL(frame.url()).origin; } catch { continue; }
    if (origin !== initial.origin) continue;
    const part = await frame.evaluate(extractText, limit - snapshot.text.length).catch(() => null);
    if (part?.text) { snapshot.text += `\n[ramka ${new URL(frame.url()).pathname}]\n${part.text}`; snapshot.truncated ||= part.truncated; }
  }
  snapshot.text = snapshot.text.slice(0, limit);
  const current = webUrl(page.url());
  if (current.href !== initial.href) throw new Error('Karta zmieniła adres podczas odczytu. Ponów odczyt.');
  const elements = token ? await captureTargets(initial.href) : [];
  return { ...snapshot, url: current.origin, elements, first_link_id: elements.find(element => element.destination)?.id ?? null };
}

function descriptor(element) {
  if (!element.isConnected || element.matches(':disabled,[aria-disabled="true"]') ||
      element.closest('[hidden],[aria-hidden="true"]') || !element.getClientRects().length ||
      !element.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) return null;
  const tag = element.tagName;
  const type = (element.getAttribute('type') || '').toLowerCase();
  const editable = element.isContentEditable && !['INPUT', 'TEXTAREA', 'SELECT'].includes(tag);
  let kind = 'button';
  if (element instanceof HTMLAnchorElement) kind = 'link';
  else if (tag === 'INPUT') kind = type === 'password' ? 'password' : ['checkbox', 'radio', 'file'].includes(type) ? type : ['submit', 'button', 'image', 'reset'].includes(type) ? 'button' : 'input';
  else if (tag === 'TEXTAREA') kind = 'textarea';
  else if (tag === 'SELECT') kind = 'select';
  else if (editable) kind = 'input';
  const control = ['input', 'textarea', 'select', 'password', 'checkbox', 'radio', 'file'].includes(kind);
  const named = element.getAttribute('aria-label') || (control ? (element.labels?.[0]?.innerText || element.getAttribute('placeholder') || element.getAttribute('name') || element.id) : (element.innerText || element.value)) || element.getAttribute('title') || '';
  const label = named.replace(/\s+/g, ' ').trim().slice(0, 120);
  const href = element instanceof HTMLAnchorElement ? element.href : '';
  if (!label) return null;
  if (href) {
    const url = new URL(href);
    if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password) return null;
  }
  // Wartość pola (bez haseł i pól z tokenami) pomaga modelowi sprawdzić, co jest już wpisane.
  let value = null;
  if (kind === 'checkbox' || kind === 'radio') value = element.checked ? 'zaznaczone' : 'niezaznaczone';
  else if (['input', 'textarea', 'select'].includes(kind) && !/pass|token|secret|csrf|key/i.test(`${element.name} ${element.id}`)) value = String(element.value ?? element.textContent ?? '').slice(0, 80);
  // Ścieżka CSS do ponownego odnalezienia elementu, gdy strona przebuduje DOM między odczytem a akcją.
  const path = [];
  for (let node = element; node && node !== document.documentElement && path.length < 8; node = node.parentElement) {
    if (node.id && /^[A-Za-z][\w-]*$/.test(node.id) && document.querySelectorAll('#' + node.id).length === 1) { path.unshift('#' + node.id); break; }
    const siblings = node.parentElement ? [...node.parentElement.children].filter(child => child.tagName === node.tagName) : [node];
    path.unshift(`${node.tagName.toLowerCase()}:nth-of-type(${siblings.indexOf(node) + 1})`);
  }
  return { label, href, kind, value, hint: path.join('>') };
}

async function captureTargets(url) {
  const previous = targets;
  targets = new Map();
  await Promise.allSettled([...previous.values()].map(target => target.handle.dispose()));
  const array = await page.evaluateHandle(() => {
    const selectors = [
      'input:not([type=hidden]):not([type=submit]):not([type=button]):not([type=image]):not([type=reset]),textarea,select,[contenteditable=""],[contenteditable="true"]',
      'article a[href], a[href]:has(h1,h2,h3,h4), h1 a[href],h2 a[href],h3 a[href],h4 a[href],a[rel="bookmark"][href]',
      'main a[href], [role="main"] a[href]',
      'a[href]',
      'button,[role="button"],input[type=submit],input[type=button]',
    ];
    const seen = new Set();
    const candidates = [];
    for (const [index, selector] of selectors.entries()) {
      let count = 0;
      for (const element of document.querySelectorAll(selector)) {
        if (seen.has(element)) continue;
        if (index >= 1 && index <= 3 && element.closest('header,nav,footer,[role="navigation"]')) continue;
        seen.add(element);
        candidates.push(element);
        if (++count >= 80) break;
      }
    }
    return candidates;
  });
  try {
    const entries = [];
    const links = new Set();
    for (const [index, candidate] of await array.getProperties()) {
      const handle = candidate.asElement();
      if (!/^\d+$/.test(index) || !handle || entries.length >= 50) { await candidate.dispose(); continue; }
      const details = await handle.evaluate(descriptor);
      if (!details || (details.href && links.has(details.href))) { await handle.dispose(); continue; }
      if (details.href) links.add(details.href);
      const id = randomUUID();
      targets.set(id, { ...details, handle, url });
      const hidden = details.value != null && [...secretValues].some(secret => details.value.length > 0 && (secret.startsWith(details.value) || details.value.includes(secret)));
      entries.push({ id, label: details.label, kind: details.kind, value: hidden ? '[z sejfu]' : details.value, destination: details.href ? new URL(details.href).origin : null });
    }
    if (currentUrl().href !== url) throw new Error('Karta zmieniła się podczas odczytu.');
    return entries;
  } finally { await array.dispose(); }
}

/** Uchwyt elementu z odczytu; gdy strona przebudowała DOM, element jest odnajdywany po zapamiętanej ścieżce (i musi mieć tę samą etykietę). */
async function liveHandle(target) {
  if (await target.handle.evaluate(element => element.isConnected).catch(() => false)) return target.handle;
  const matches = target.hint ? page.locator(target.hint) : null;
  if (!matches || await matches.count() !== 1) throw new Error('Element wygasł. Odczytaj kartę ponownie.');
  const fresh = await matches.elementHandle();
  const details = fresh ? await fresh.evaluate(descriptor) : null;
  if (!details || details.label !== target.label) throw new Error('Element zmienił się od chwili odczytu. Odczytaj kartę ponownie.');
  await target.handle.dispose().catch(() => {});
  target.handle = fresh;
  return fresh;
}

async function click(token, id) {
  const initial = scoped(token);
  const target = targets.get(id);
  if (!target || target.url !== initial.href) throw new Error('Element wygasł. Odczytaj kartę ponownie.');
  targets.delete(id);
  target.handle = await liveHandle(target);
  const destination = target.href ? new URL(target.href) : null;
  const external = !!destination && destination.origin !== initial.origin;
  const originalPages = new Set(context.pages());
  let cursor;
  try {
    const check = await target.handle.evaluate(descriptor);
    if (!check || check.label !== target.label || check.href !== target.href) {
      throw new Error('Element zmienił się od chwili odczytu.');
    }
    await page.bringToFront();
    await target.handle.scrollIntoViewIfNeeded({ timeout: 3000 });
    const box = await target.handle.boundingBox();
    if (!box || scoped(token).href !== initial.href) throw new Error('Element jest już niedostępny.');
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    cursor = await page.evaluateHandle(({ x, y }) => {
      const dot = document.createElement('div');
      Object.assign(dot.style, {
        position: 'fixed', zIndex: '2147483647', pointerEvents: 'none', width: '18px', height: '18px',
        borderRadius: '50%', background: '#f59e0b', border: '2px solid white',
        boxShadow: '0 0 0 4px #f59e0b55', left: (x - 9) + 'px', top: (y - 9) + 'px',
      });
      document.documentElement.append(dot);
      dot.animate([{ transform: 'translate(-60px, -40px)' }, { transform: 'translate(0, 0)' }], 260);
      return dot;
    }, { x, y });
    await page.mouse.move(x, y, { steps: 12 });
    await new Promise(resolve => setTimeout(resolve, 270));
    if (scoped(token).href !== initial.href) throw new Error('Karta zmieniła się przed kliknięciem.');
    const latest = await target.handle.evaluate(descriptor);
    if (!latest || latest.label !== target.label || latest.href !== target.href) throw new Error('Element zmienił się przed kliknięciem.');
    if (external) {
      destination.hash = '';
      approvedDestination = destination.href;
    }
    await target.handle.click({ timeout: 4000 });
    await new Promise(resolve => setTimeout(resolve, 250));
    if (external) {
      const opened = context?.pages().find(candidate => !originalPages.has(candidate)
        && candidate.url().startsWith(destination.origin + '/'));
      if (opened) page = opened;
    }
    return { clicked: true, external };
  } finally {
    await cursor?.evaluate(dot => dot.remove()).catch(() => {});
    await cursor?.dispose().catch(() => {});
    await target.handle.dispose().catch(() => {});
    if (external) await revoke();
  }
}

const KEY_ALLOWED = /^(Enter|Tab|Escape|Backspace|Delete|Space|ArrowUp|ArrowDown|ArrowLeft|ArrowRight|PageUp|PageDown|Home|End|F[1-9]|F1[0-2])$/;
const NO_TEXT_TYPES = ['checkbox', 'radio', 'file', 'submit', 'button', 'image', 'reset', 'range', 'color'];

async function settle() {
  await page.waitForLoadState('domcontentloaded', { timeout: 3000 }).catch(() => {});
  await new Promise(resolve => setTimeout(resolve, 250));
}

/** Akcje na udostępnionej karcie poza kliknięciem: type, press, scroll, goto, wait oraz odczyty read_html i console. */
async function act(token, message) {
  const initial = scoped(token);
  const { kind, id, text = '', key = '', url = '', selector = '', amount = 0 } = message;
  const target = id ? targets.get(id) : undefined;
  if (id && (!target || target.url !== initial.href)) throw new Error('Element wygasł. Odczytaj kartę ponownie.');
  switch (kind) {
    case 'type': {
      if (!target) throw new Error('Podaj element z bieżącego odczytu.');
      if (target.kind === 'password' && message.secret !== true) throw new Error('To pole hasła. Wpisz w nim wyłącznie odwołanie do sejfu poświadczeń; haseł podanych wprost model nie wpisuje.');
      if (!['input', 'textarea', 'select', 'password'].includes(target.kind)) throw new Error('Do tego elementu użyj kliknięcia, nie wpisywania.');
      const handle = await liveHandle(target);
      const info = await handle.evaluate(element => ({ tag: element.tagName, type: (element.getAttribute('type') || '').toLowerCase() }));
      if (NO_TEXT_TYPES.includes(info.type)) throw new Error('To pole nie przyjmuje tekstu. Użyj kliknięcia.');
      await handle.scrollIntoViewIfNeeded({ timeout: 3000 });
      if (info.tag === 'SELECT') { try { await handle.selectOption({ label: text }, { timeout: 3000 }); } catch { await handle.selectOption(text, { timeout: 3000 }); } }
      else await handle.fill(text, { timeout: 4000 });
      if (message.secret === true && text) secretValues.add(text);
      return { message: `Wpisano ${message.secret === true ? 'dane z sejfu' : 'tekst'} w polu „${target.label}”.` };
    }
    case 'press': {
      if (!KEY_ALLOWED.test(key)) throw new Error('Niedozwolony klawisz.');
      if (target) await (await liveHandle(target)).focus();
      await page.keyboard.press(key);
      await settle();
      return { message: `Naciśnięto ${key}. Odczytaj kartę, żeby zobaczyć efekt.` };
    }
    case 'scroll': {
      const direction = ['up', 'down', 'top', 'bottom'].includes(text) ? text : 'down';
      const pixels = Math.max(100, Math.min(Number(amount) || 700, 5000));
      if (direction === 'top') await page.evaluate(() => window.scrollTo(0, 0));
      else if (direction === 'bottom') await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
      else await page.mouse.wheel(0, direction === 'down' ? pixels : -pixels);
      await new Promise(resolve => setTimeout(resolve, 300));
      return { message: `Przewinięto (${direction}).` };
    }
    case 'goto': {
      let next;
      try { next = webUrl(url); } catch { throw new Error('Podaj adres HTTP lub HTTPS bez danych logowania.'); }
      if (next.origin !== initial.origin) throw new Error('Adres jest poza udostępnioną domeną. Użytkownik musi najpierw otworzyć i udostępnić kartę tej domeny.');
      try { await page.goto(next.href, { waitUntil: 'domcontentloaded', timeout: 12000 }); }
      catch { throw new Error('Strona nie wczytała się w limicie czasu.'); }
      await settle();
      return { message: `Otwarto ${next.pathname}${next.search}. Odczytaj kartę ponownie.` };
    }
    case 'wait': {
      const timeout = Math.max(500, Math.min(Number(amount) || 5000, 15000));
      if (selector) await page.locator(selector).first().waitFor({ state: 'visible', timeout }).catch(() => { throw new Error('Element nie pojawił się w limicie czasu.'); });
      else if (text) await page.getByText(text).first().waitFor({ state: 'visible', timeout }).catch(() => { throw new Error('Tekst nie pojawił się w limicie czasu.'); });
      else await new Promise(resolve => setTimeout(resolve, timeout));
      return { message: 'Warunek oczekiwania spełniony.' };
    }
    case 'read_html': {
      const limit = 20_000;
      const result = await page.evaluate(({ sel, max }) => {
        const root = document.querySelector(sel);
        if (!root) return null;
        const clone = root.cloneNode(true);
        clone.querySelectorAll('script,style,noscript,template,iframe,svg,link,meta').forEach(node => node.remove());
        for (const element of [clone, ...clone.querySelectorAll('*')]) {
          const secret = element.tagName === 'INPUT' && (['password', 'hidden'].includes((element.getAttribute('type') || '').toLowerCase()) || /pass|token|secret|csrf|key/i.test(element.getAttribute('name') || ''));
          for (const attribute of [...element.attributes]) {
            if (/^on/i.test(attribute.name) || attribute.name === 'style' || (attribute.name === 'value' && secret) || (/^(href|src|action)$/i.test(attribute.name) && /^\s*javascript:/i.test(attribute.value))) element.removeAttribute(attribute.name);
          }
        }
        const html = clone.outerHTML.replace(/\s+/g, ' ');
        return { html: html.slice(0, max), truncated: html.length > max };
      }, { sel: selector || 'body', max: limit }).catch(() => { throw new Error('Nieprawidłowy selektor CSS.'); });
      if (!result) throw new Error('Nie znaleziono elementu o podanym selektorze.');
      return { message: result.html + (result.truncated ? '\n[… obcięto]' : '') };
    }
    case 'console': {
      const lines = consoleLog.slice(-100).map(entry => `${entry.at} [${entry.type}] ${entry.text}`);
      return { message: lines.length ? lines.join('\n') : 'Konsola jest pusta (od otwarcia karty).' };
    }
    default: throw new Error('Nieznana akcja przeglądarki.');
  }
}

(async () => {
  try {
    for await (const line of input) {
      let reply;
      try {
        const message = JSON.parse(line);
        const { action, url, token, id } = message;
        if (action === 'close') break;
        let result;
        switch (action) {
          case 'open': result = await open(url); break;
          case 'read': result = await read(token); break;
          case 'share': result = await share(token); break;
          case 'revoke': await revoke(); break;
          case 'click': result = await click(token, id); break;
          case 'act': result = await act(token, message); break;
          default: throw new Error('Nieznana operacja przeglądarki.');
        }
        reply = { ok: true, result };
      } catch (error) {
        reply = { ok: false, error: error.message.startsWith('page.') ? 'Nie udało się odczytać karty. Spróbuj ponownie.' : error.message };
      }
      process.stdout.write(JSON.stringify(reply) + '\n');
    }
  } finally {
    input.close();
    process.stdin.destroy();
    await context?.close().catch(() => {});
  }
})().catch(() => { process.exitCode = 1; });

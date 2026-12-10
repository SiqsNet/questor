// Wyciąganie tekstów interfejsu do src/i18n/pl.json (kompilator TypeScript, bez zgadywania regexem).
// Użycie (z katalogu z linuksowym node_modules, np. kopii FE):
//   node .tools/i18n-extract.cjs list  <plik.tsx…>              → kandydaci (JSON) na stdout
//   node .tools/i18n-extract.cjs apply <pl.json> <skip.json> <plik.tsx…>
// skip.json: { "<ścieżka pliku>": ["dokładny tekst do pominięcia", …] } — np. treści wysyłane do modeli.
// Zamienia: tekst JSX (scalając sąsiednie wyrażenia w parametry {{x}}), atrybuty title/placeholder/aria-label/alt/label
// oraz literały wyglądające na tekst dla człowieka na `tr('<plik>.<slug>', {...})`. Literały poza funkcjami (stałe modułu)
// tylko raportuje jako `module` — wymagają ręcznej zmiany, bo liczyłyby się raz, przy imporcie.
const ts = require(require.resolve('typescript', { paths: [process.cwd()] }));
const fs = require('node:fs');
const path = require('node:path');

const PL = /[ąćęłńóśźżĄĆĘŁŃÓŚŹŻ]/;
// Nazwy własne zostają bez tłumaczenia.
const PROPER = new Set(['Claude Code', 'Codex', 'OpenAI', 'OpenRouter', 'AI Proxy', 'PowerShell', 'PowerShell 7', 'Windows PowerShell', 'MCP', 'SSH', 'Quaestor', 'Claude', 'Edge', 'Chrome', 'OpenSSH', 'GitHub', 'SQLite', 'JSON', 'Markdown', 'CSV', 'Node.js', 'WSL']);
const TEXT_ATTRS = new Set(['title', 'placeholder', 'aria-label', 'alt', 'label', 'aria-description', 'aria-roledescription']);
const CODE_ATTRS = new Set(['className', 'key', 'role', 'type', 'id', 'href', 'value', 'name', 'htmlFor', 'language', 'autoComplete', 'inputMode', 'pattern', 'accept', 'rel', 'target', 'lang', 'dir', 'method', 'src', 'viewBox', 'd', 'fill', 'stroke']);
const CODE_PROPS = new Set(['id', 'key', 'kind', 'type', 'cmd', 'className', 'icon', 'role', 'language', 'mode', 'provider', 'status', 'value', 'command', 'tool', 'section', 'phase', 'category', 'event', 'action', 'level', 'format', 'path', 'url', 'shell', 'theme', 'speaker', 'name_id', 'view', 'state', 'outcome']);
const CODE_CALLS = new Set(['invoke', 'includes', 'startsWith', 'endsWith', 'split', 'replace', 'replaceAll', 'querySelector', 'querySelectorAll', 'getElementById', 'addEventListener', 'removeEventListener', 'setAttribute', 'getAttribute', 'getPropertyValue', 'setProperty', 'matchMedia', 'require', 'emit', 'listen', 'indexOf', 'lastIndexOf', 'padStart', 'padEnd', 'join', 'test', 'match', 'localStorage', 'getItem', 'setItem', 'removeItem', 'createElement', 'tr', 't', 'add', 'remove', 'toggle', 'contains', 'has', 'get', 'set', 'delete', 'Date', 'RegExp', 'URL']);

const fold = s => s.normalize('NFD').replace(/[̀-ͯ]/g, '').replace(/ł/g, 'l').replace(/Ł/g, 'L');
const slug = text => fold(text).toLowerCase().replace(/\{\{[^}]+\}\}/g, ' ').replace(/[^a-z0-9]+/g, ' ').trim().split(/\s+/).filter(Boolean).slice(0, 5).join('_') || 'text';

// Teksty wymuszone (np. z raportu i18n-check): I18N_FORCE='["tekst", …]' (porównanie po trim).
const FORCE = new Set(JSON.parse(process.env.I18N_FORCE || '[]').map(t => t.trim()));
function looksHuman(text) {
  const s = text.trim();
  if (FORCE.has(s)) return true;
  if (PROPER.has(s)) return false;
  if (!s || !/[A-Za-ząćęłńóśźżĄĆĘŁŃÓŚŹŻ]/.test(s)) return false;
  if (PL.test(s)) return true;
  if (/^[a-z0-9_.:\/\-@#$%*+=<>|\\]+$/.test(s)) return false;          // identyfikatory, ścieżki, klasy CSS
  if (/^(https?:|mcp__|--|\.|\/)/.test(s)) return false;
  if (/^[A-Z][A-Za-z0-9]*$/.test(s) && s.length <= 3) return false;     // kody (PL, EN, OK)
  return /^[A-ZĄĆĘŁŃÓŚŹŻ]/.test(s) && /[a-ząćęłńóśźż]/.test(s);
}

function insideFunction(node) {
  for (let p = node.parent; p; p = p.parent) if (ts.isFunctionLike(p)) return true;
  return false;
}

function codeContext(node) {
  const p = node.parent;
  if (!p) return true;
  if (ts.isImportDeclaration(p) || ts.isExportDeclaration(p) || ts.isLiteralTypeNode(p) || ts.isExternalModuleReference(p)) return true;
  if (ts.isElementAccessExpression(p) && p.argumentExpression === node) return true;
  if ((ts.isPropertyAssignment(p) || ts.isPropertyDeclaration(p)) && p.name === node) return true;
  if (ts.isPropertyAssignment(p) && ts.isIdentifier(p.name) && CODE_PROPS.has(p.name.text)) return true;
  if (ts.isBinaryExpression(p) && [ts.SyntaxKind.EqualsEqualsEqualsToken, ts.SyntaxKind.ExclamationEqualsEqualsToken, ts.SyntaxKind.EqualsEqualsToken, ts.SyntaxKind.ExclamationEqualsToken, ts.SyntaxKind.InKeyword].includes(p.operatorToken.kind)) return true;
  if (ts.isCaseClause(p)) return true;
  if (ts.isJsxAttribute(p)) return !TEXT_ATTRS.has(p.name.getText());
  if (ts.isJsxExpression(p) && ts.isJsxAttribute(p.parent) && CODE_ATTRS.has(p.parent.name.getText())) return true;
  if (ts.isArrayLiteralExpression(p) && ts.isPropertyAccessExpression(p.parent?.parent?.expression ?? {}) && p.parent.parent.expression.name?.text === 'includes') return true;
  if (ts.isCallExpression(p) || ts.isNewExpression(p)) {
    const callee = p.expression;
    const name = ts.isIdentifier(callee) ? callee.text : ts.isPropertyAccessExpression(callee) ? callee.name.text : '';
    if (CODE_CALLS.has(name)) return true;
    if (ts.isPropertyAccessExpression(callee) && ts.isIdentifier(callee.expression) && /^(api|pluginsApi|backupApi|configApi|invoke|window|document|console)$/.test(callee.expression.text)) return true;
  }
  return false;
}

function paramName(expr, used) {
  let base = ts.isIdentifier(expr) ? expr.text : ts.isPropertyAccessExpression(expr) ? expr.name.text : 'value';
  base = base.replace(/[^A-Za-z0-9_]/g, '') || 'value';
  let name = base, i = 2;
  while (used.has(name)) name = base + i++;
  used.add(name);
  return name;
}

const hasJsx = node => { let found = false; const visit = n => { if (found) return; if (ts.isJsxElement(n) || ts.isJsxSelfClosingElement(n) || ts.isJsxFragment(n)) { found = true; return; } ts.forEachChild(n, visit); }; visit(node); return found; };

function analyze(file) {
  const source = fs.readFileSync(file, 'utf8');
  const sf = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true, file.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const found = [];
  const handled = new Set();
  const textOf = n => source.slice(n.getStart(sf), n.getEnd());
  const getterOf = node => {
    const p = node.parent;
    if (p && ts.isPropertyAssignment(p) && p.initializer === node && (ts.isIdentifier(p.name) || ts.isStringLiteral(p.name)))
      return { start: p.getStart(sf), end: p.getEnd(), name: ts.isIdentifier(p.name) ? p.name.text : JSON.stringify(p.name.text) };
    return null;
  };
  const add = (node, kind, text, params, start = node.getStart(sf), end = node.getEnd(), lead = '', trail = '') =>
    found.push({ kind, text, params, start, end, lead, trail, module: !insideFunction(node), getter: getterOf(node), line: sf.getLineAndCharacterOfPosition(start).line + 1 });

  function visit(node) {
    if (handled.has(node)) return;
    // Element JSX z samym tekstem i prostymi wyrażeniami → jeden klucz z parametrami.
    if ((ts.isJsxElement(node) || ts.isJsxFragment(node)) && node.children.length > 1) {
      const kids = node.children;
      const simple = kids.every(k => (ts.isJsxText(k) && !/\n/.test(k.text)) || (ts.isJsxExpression(k) && k.expression && !hasJsx(k.expression)));
      const anyText = kids.some(k => ts.isJsxText(k) && looksHuman(k.text));
      if (simple && anyText) {
        const used = new Set(); const params = [];
        let text = '';
        for (const k of kids) {
          if (ts.isJsxText(k)) text += k.text;
          else { const n = paramName(k.expression, used); params.push([n, textOf(k.expression)]); text += `{{${n}}}`; }
        }
        const lead = text.match(/^\s*/)[0], trail = text.match(/\s*$/)[0];
        add(node, 'jsxgroup', text.trim(), params, kids[0].pos, kids[kids.length - 1].getEnd(), lead, trail);
        kids.forEach(k => handled.add(k));
        return;
      }
    }
    if (ts.isJsxText(node) && looksHuman(node.text)) {
      const raw = node.text; const trimmed = raw.trim();
      if (/\n/.test(raw.trim())) { add(node, 'jsxtext-multiline', trimmed.replace(/\s+/g, ' '), [], node.pos, node.end); return; }
      const lead = raw.match(/^\s*/)[0], trail = raw.match(/\s*$/)[0];
      add(node, 'jsxtext', trimmed, [], node.pos + lead.length, node.end - trail.length);
      return;
    }
    if (ts.isJsxAttribute(node) && node.initializer && ts.isStringLiteral(node.initializer) && TEXT_ATTRS.has(node.name.getText()) && looksHuman(node.initializer.text)) {
      add(node.initializer, 'attr', node.initializer.text, []);
      return;
    }
    if ((ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) && !ts.isJsxAttribute(node.parent) && looksHuman(node.text) && !codeContext(node)) {
      add(node, 'string', node.text, []);
      return;
    }
    if (ts.isTemplateExpression(node) && !codeContext(node)) {
      const used = new Set(); const params = [];
      let text = node.head.text;
      for (const span of node.templateSpans) { const n = paramName(span.expression, used); params.push([n, textOf(span.expression)]); text += `{{${n}}}` + span.literal.text; }
      if (looksHuman(text.replace(/\{\{[^}]+\}\}/g, ' '))) { add(node, 'template', text, params); node.templateSpans.forEach(s => handled.add(s)); }
      ts.forEachChild(node, visit);
      return;
    }
    ts.forEachChild(node, visit);
  }
  visit(sf);
  return { source, found };
}

function stemOf(file) { return path.basename(file).replace(/\.(tsx?|cjs)$/, '').replace(/[^a-z0-9]+/gi, '_').toLowerCase(); }

const [mode, ...rest] = process.argv.slice(2);
if (mode === 'list') {
  for (const file of rest) {
    const { found } = analyze(file);
    for (const f of found) console.log(JSON.stringify({ file: path.basename(file), line: f.line, kind: f.kind, module: f.module, text: f.text, params: f.params.map(p => p[0] + '=' + p[1]) }));
  }
} else if (mode === 'apply') {
  const [plPath, skipPath, ...files] = rest;
  const pl = JSON.parse(fs.readFileSync(plPath, 'utf8'));
  const skip = skipPath && fs.existsSync(skipPath) ? JSON.parse(fs.readFileSync(skipPath, 'utf8')) : {};
  const byText = new Map(Object.entries(pl).map(([k, v]) => [v, k]));
  let total = 0;
  for (const file of files) {
    const { source, found } = analyze(file);
    const skipped = new Set(skip[path.basename(file)] ?? []);
    const stem = stemOf(file);
    const edits = [];
    const manual = [];
    for (const f of found) {
      if (skipped.has(f.text)) continue;
      if ((f.module && !f.getter) || f.kind === 'jsxtext-multiline') { manual.push(f); continue; }
      let key = byText.get(f.text);
      if (!key || !key.startsWith(stem + '.')) {
        const base = `${stem}.${slug(f.text)}`; key = base; let i = 2;
        while (pl[key] !== undefined && pl[key] !== f.text) key = `${base}_${i++}`;
        pl[key] = f.text; byText.set(f.text, key);
      }
      const args = f.params.length ? `, { ${f.params.map(([n, e]) => n === e ? n : `${n}: ${e}`).join(', ')} }` : '';
      const call = `tr('${key}'${args})`;
      const replacement = f.kind === 'attr' ? `{${call}}` : f.kind.startsWith('jsx') ? `${f.lead}{${call}}${f.trail}` : call;
      if (f.module && f.getter) { edits.push([f.getter.start, f.getter.end, `get ${f.getter.name}() { return ${call}; }`]); continue; }
      edits.push([f.start, f.end, f.kind === 'jsxtext' ? `{${call}}` : replacement]);
    }
    edits.sort((a, b) => b[0] - a[0]);
    let out = source;
    for (const [s, e, r] of edits) out = out.slice(0, s) + r + out.slice(e);
    if (edits.length && !/import \{[^}]*\btr\b[^}]*\} from '\.\.?\/i18n'/.test(out)) {
      const rel = path.relative(path.dirname(file), path.join(path.dirname(plPath), 'index')).replace(/\\/g, '/').replace(/\/index$/, '');
      const spec = rel.startsWith('.') ? rel : './' + rel;
      const nl = out.includes('\r\n') ? '\r\n' : '\n';
      const lines = out.split(nl); let last = -1;
      for (let i = 0; i < Math.min(lines.length, 80); i++) if (/^import .* from '.*';\s*$/.test(lines[i]) || /^import '.*';\s*$/.test(lines[i])) last = i;
      lines.splice(last + 1, 0, `import { tr } from '${spec}';`);
      out = lines.join(nl);
    }
    fs.writeFileSync(file, out);
    total += edits.length;
    console.log(`${path.basename(file)}: ${edits.length} zamian` + (manual.length ? `, do ręcznej zmiany ${manual.length}: ` + manual.map(m => `${m.line}:${m.kind}${m.module ? '(moduł)' : ''} „${m.text.slice(0, 50)}”`).join(' | ') : ''));
  }
  fs.writeFileSync(plPath, JSON.stringify(pl, null, 2) + '\n');
  console.log(`Razem ${total}, kluczy w słowniku ${Object.keys(pl).length}.`);
} else {
  console.error('Użycie: list <pliki…> | apply <pl.json> <skip.json> <pliki…>');
  process.exit(2);
}

// Test kontrolny tłumaczeń (16.11.2026). Uruchamiaj z katalogu z node_modules (typescript):
//   node .tools/i18n-check.cjs [wtyczka-języka.json …]
// 1) w src/**/*.ts(x) poza src/i18n brak polskich znaków w literałach i tekście JSX (wyjątek: komentarz `i18n-ignore` w tej linii),
// 2) każdy klucz z tr('…')/t('…') istnieje w pl.json, 3) nieużywane klucze pl.json → ostrzeżenie,
// 4) wtyczki języka: brakujące/nadmiarowe klucze i zgodność parametrów {{…}} z pl.json.
const ts = require(require.resolve('typescript', { paths: [process.cwd()] }));
const fs = require('node:fs');
const path = require('node:path');

const root = path.join(__dirname, '..', 'src');
const pl = JSON.parse(fs.readFileSync(path.join(root, 'i18n', 'pl.json'), 'utf8'));
const PL = /[ąćęłńóśźżĄĆĘŁŃÓŚŹŻ]/;
const PLURAL = /_(zero|one|two|few|many|other)$/;
const base = key => key.replace(PLURAL, '');
const params = text => [...String(text).matchAll(/\{\{\s*([^}\s]+)\s*\}\}/g)].map(m => m[1]).sort().join(',');
const errors = [], warnings = [], used = new Set();
// Nazwy własne i skróty, które zostają bez tłumaczenia.
const PROPER = /\b(Claude Code|Claude|Codex|OpenAI|OpenRouter|AI Proxy|Proxy|PowerShell|Windows|Linux|bash|pwsh|MCP|SSH|STDIO|HTTP|HTTPS|JSON|CSV|Markdown|SQLite|Quaestor|Edge|OpenSSH|GitHub|USD|MiB|KB|MB|GB|API|CLI|URL|IP|PID|ID|OK|TLS|DPAPI|OCR|PTY|known_hosts|before_id|exe|EXE|v)\b/g;
const TEXT_ATTRS = new Set(['title', 'placeholder', 'aria-label', 'alt', 'label', 'aria-description']);
/** Tekst dla człowieka bez polskich znaków: słowo z co najmniej 2 liter po usunięciu nazw własnych. */
const wordy = text => /[A-Za-z]{2,}/.test(String(text).replace(PROPER, ' ').replace(/\{\{[^}]+\}\}/g, ' ').replace(/[\w.-]+\.(json|tsx?|md|exe|sqlite3?)/g, ' '));
const humanLiteral = text => wordy(text) && !/^(ssh|ssh-[a-z0-9]+|claude|codex|git|npm|pnpm|node)\b/.test(String(text).trim()) && !/^[a-z0-9_.:\/@#-]+$/.test(String(text).trim()) && !/^(https?:|mcp__|--)/.test(String(text).trim());

function files(dir) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap(e => {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) return e.name === 'i18n' ? [] : files(p);
    return /\.(ts|tsx)$/.test(e.name) && !e.name.endsWith('.d.ts') ? [p] : [];
  });
}

for (const file of files(root)) {
  const source = fs.readFileSync(file, 'utf8');
  const lines = source.split(/\r?\n/);
  const sf = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true, file.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const rel = path.relative(path.join(root, '..'), file);
  const visit = node => {
    const text = ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node) || ts.isJsxText(node) || ts.isTemplateHead(node) || ts.isTemplateMiddle(node) || ts.isTemplateTail(node) ? node.text : null;
    if (text !== null && PL.test(text)) {
      const line = sf.getLineAndCharacterOfPosition(node.getStart(sf)).line;
      if (!/i18n-ignore/.test(lines[line])) errors.push(`${rel}:${line + 1}: polski tekst poza słownikiem: „${text.trim().slice(0, 70)}”`);
    }
    const line = () => sf.getLineAndCharacterOfPosition(node.getStart(sf)).line;
    const ignored = () => /i18n-ignore/.test(lines[line()]);
    // Tekst JSX bez polskich znaków też musi iść przez słownik.
    if (ts.isJsxText(node) && !PL.test(node.text) && humanLiteral(node.text) && !ignored()) errors.push(`${rel}:${line() + 1}: tekst JSX poza słownikiem: „${node.text.trim().slice(0, 70)}”`);
    if (ts.isJsxAttribute(node) && TEXT_ATTRS.has(node.name.getText()) && node.initializer && ts.isStringLiteral(node.initializer) && !PL.test(node.initializer.text) && humanLiteral(node.initializer.text) && !ignored())
      errors.push(`${rel}:${line() + 1}: atrybut ${node.name.getText()} poza słownikiem: „${node.initializer.text.slice(0, 70)}”`);
    // Literał w wyrażeniu JSX ({x ? 'A' : 'B'}, {a || 'B'}, {'A' + b}) — trafia wprost na ekran.
    if ((ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) && !PL.test(node.text) && humanLiteral(node.text) && !ignored()) {
      let p = node.parent, child = node, shown = false;
      while (p && (ts.isParenthesizedExpression(p) || (ts.isConditionalExpression(p) && child !== p.condition) || (ts.isBinaryExpression(p) && [ts.SyntaxKind.BarBarToken, ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.PlusToken].includes(p.operatorToken.kind)) || (ts.isBinaryExpression(p) && p.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken && child === p.right))) { child = p; p = p.parent; }
      if (p && ts.isJsxExpression(p) && !ts.isJsxAttribute(p.parent)) shown = true;
      if (shown) errors.push(`${rel}:${line() + 1}: tekst w wyrażeniu JSX poza słownikiem: „${node.text.trim().slice(0, 60)}”`);
    }
    if (ts.isCallExpression(node) && ts.isIdentifier(node.expression) && ['tr', 't'].includes(node.expression.text) && node.arguments[1] && ts.isObjectLiteralExpression(node.arguments[1])) {
      for (const prop of node.arguments[1].properties) {
        const value = ts.isPropertyAssignment(prop) ? prop.initializer : null;
        if (!value) continue;
        // Parametr `a && b` daje „false” w tekście (i18next zamienia go na napis).
        if (ts.isBinaryExpression(value) && value.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken && !ignored()) errors.push(`${rel}:${line() + 1}: parametr tr() z && (pokaże „false”): ${prop.name.getText()}`);
        const literals = []; const collect = n => { if ((ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n) || ts.isTemplateHead(n) || ts.isTemplateMiddle(n) || ts.isTemplateTail(n)) && !(ts.isCallExpression(n.parent) && ts.isIdentifier(n.parent.expression) && ['tr', 't'].includes(n.parent.expression.text))) literals.push(n.text); if (!ts.isCallExpression(n) || !ts.isIdentifier(n.expression) || !['tr', 't'].includes(n.expression.text)) ts.forEachChild(n, collect); };
        collect(value);
        for (const text of literals) if (!PL.test(text) && humanLiteral(text) && !ignored()) errors.push(`${rel}:${line() + 1}: tekst w parametrze tr() poza słownikiem: „${text.trim().slice(0, 60)}”`);
      }
    }
    if (ts.isCallExpression(node) && ts.isIdentifier(node.expression) && ['tr', 't'].includes(node.expression.text) && node.arguments[0] && ts.isStringLiteral(node.arguments[0])) {
      const key = node.arguments[0].text; used.add(key);
      const hasKey = key in pl || Object.keys(pl).some(k => base(k) === key && PLURAL.test(k));
      if (!hasKey) errors.push(`${rel}:${sf.getLineAndCharacterOfPosition(node.getStart(sf)).line + 1}: brak klucza w pl.json: ${key}`);
    }
    ts.forEachChild(node, visit);
  };
  visit(sf);
}

const unused = Object.keys(pl).filter(k => !used.has(k) && !used.has(base(k)));
if (unused.length) warnings.push(`Nieużywane klucze pl.json (${unused.length}): ${unused.slice(0, 15).join(', ')}${unused.length > 15 ? ' …' : ''}`);

for (const pluginPath of process.argv.slice(2)) {
  const plugin = JSON.parse(fs.readFileSync(pluginPath, 'utf8').replace(/^﻿/, ''));
  const strings = plugin?.data?.strings ?? {};
  const name = path.basename(pluginPath);
  const pluginBases = new Set(Object.keys(strings).map(base));
  for (const key of Object.keys(pl)) {
    if (PLURAL.test(key)) { if (!(base(key) + '_other' in strings) && !(base(key) in strings)) errors.push(`${name}: brak formy liczby mnogiej ${base(key)}_other`); continue; }
    if (!(key in strings)) { errors.push(`${name}: brak klucza ${key}`); continue; }
    if (params(strings[key]) !== params(pl[key])) errors.push(`${name}: inne parametry w ${key}: [${params(strings[key])}] zamiast [${params(pl[key])}]`);
  }
  const plBases = new Set(Object.keys(pl).map(base));
  for (const key of Object.keys(strings)) if (!(key in pl) && !plBases.has(base(key))) errors.push(`${name}: nadmiarowy klucz ${key}`);
  void pluginBases;
}

for (const w of warnings) console.log('UWAGA: ' + w);
if (errors.length) { console.log(errors.join('\n')); console.log(`\nBłędy: ${errors.length}`); process.exit(1); }
console.log(`OK: ${Object.keys(pl).length} kluczy, ${used.size} użytych w kodzie.`);

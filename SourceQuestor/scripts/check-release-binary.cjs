// Check the actual release artifact, without printing potential secret values.
const fs = require('node:fs');
const path = require('node:path');
const file = path.resolve(process.argv[2] || path.join(__dirname, '../../release/Quaestor.exe'));
const bytes = fs.readFileSync(file);
if (bytes.toString('ascii', 0, 2) !== 'MZ') throw new Error('Expected a Windows PE executable');
const patterns = [
  ['provider token', /\b(?:sk_live_|sk_test_|rk_live_|rk_test_|whsec_|github_pat_|ghp_|gho_|ghu_|ghs_|ghr_|cp_|sk-)[A-Za-z0-9_-]{20,}/g],
  ['local build path', /[A-Z]:\\(?:CODEX\\|Users\\(?!nazwa\\)[A-Za-z0-9._-]+\\)/gi],
];
const findings = [];
for (const encoding of ['latin1', 'utf16le']) {
  const text = bytes.toString(encoding);
  for (const [kind, pattern] of patterns) {
    pattern.lastIndex = 0;
    for (const match of text.matchAll(pattern)) findings.push({ kind, encoding, offset: match.index });
  }
}
if (findings.length) {
  console.error(JSON.stringify({ result: 'FAIL', findings }));
  process.exit(1);
}
console.log(JSON.stringify({ result: 'PASS', executableBytes: bytes.length }));

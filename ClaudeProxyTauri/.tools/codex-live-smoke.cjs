// Identyczny scenariusz podglądu, zgód i zatrzymania dla obu adapterów.
const fs = require('node:fs');
const path = require('node:path');
const Module = require('node:module');
const source = fs.readFileSync(path.join(__dirname, 'claude-code-live-smoke.cjs'), 'utf8')
  .replaceAll('claude_code', 'codex').replaceAll('Claude Code', 'Codex').replace('claude-code-live-smoke: OK','codex-live-smoke: OK');
const scenario = new Module(__filename, module);
scenario.filename = __filename; scenario.paths = module.paths;
scenario._compile(source, __filename);

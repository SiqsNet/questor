// Ten sam kontrakt UI co Claude Code: źródło scenariusza jest wspólne.
const fs = require('node:fs');
const path = require('node:path');
const Module = require('node:module');
const source = fs.readFileSync(path.join(__dirname, 'claude-code-ui-smoke.cjs'), 'utf8')
  .replaceAll('claude_code', 'codex').replaceAll('Claude Code', 'Codex')
  .replace('  assert.deepEqual(errors,[]);', `
  await page.evaluate(()=>{const f=window.__claudeFixture;f.sending=false;f.delegate=false;f.messages.push({id:'MQ',conversation_id:'A',role:'assistant',content:'Pytanie',status:'success',created_at:new Date().toISOString(),provider:'codex',action:{id:'Q',type:'codex_tool',status:'pending_approval',script:JSON.stringify({tool_name:'Pytanie do użytkownika',request_kind:'question',input:{questions:[{id:'choice',question:'Wybierz wariant',options:[{label:'Wariant A',description:'Pierwszy'}]}]}})}});f.emit('data_changed',null);});
  const question=page.locator('.claude-code-card',{hasText:'Pytanie do użytkownika'});
  await question.getByLabel('Wybierz wariant',{exact:true}).selectOption('Wariant A');
  assert.equal(await question.getByRole('button',{name:'Wykonaj zawsze',exact:true}).count(),0);
  await question.getByRole('button',{name:'Wyślij odpowiedzi',exact:true}).click();
  await page.waitForFunction(()=>window.__claudeFixture.calls.some(c=>c.cmd==='answer_agent_question'&&c.args.id==='Q'&&c.args.answers.choice==='Wariant A'));
  assert.deepEqual(errors,[]);`)
  .replace('claude-code-ui-smoke: OK','codex-ui-smoke: OK');
const scenario = new Module(__filename, module);
scenario.filename = __filename; scenario.paths = module.paths;
scenario._compile(source, __filename);

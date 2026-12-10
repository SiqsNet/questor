// Wspólny scenariusz SSH rozszerzony o niezależne okno ręczne nad dockiem agenta.
const fs=require('node:fs');const path=require('node:path');const Module=require('node:module');
const source=fs.readFileSync(path.join(__dirname,'ssh-chat-smoke.cjs'),'utf8')
 .replace('  const startArgs=', `
  await visible().getByRole('button',{name:'Przypnij terminal z prawej',exact:true}).click();
  await visible().getByRole('button',{name:'Zduplikuj sesję SSH',exact:true}).click();
  const manual=page.getByRole('dialog',{name:'SSH — sesja ręczna',exact:true});
  await manual.getByText('Zalogowano do powłoki SSH.',{exact:true}).waitFor();
  assert.ok(await manual.evaluate(el=>el.classList.contains('ssh-layout-window')));
  const starts=await page.evaluate(()=>window.__runtimeFixture.calls.filter(c=>c.cmd==='ssh_terminal_start').map(c=>c.args));
  assert.equal(starts.length,2);assert.equal(starts[1].manualOnly,true);assert.equal(starts[1].profileId,starts[0].profileId);assert.equal(starts[1].target,starts[0].target);assert.notEqual(starts[0].id,starts[1].id);
  assert.equal(await manual.getByRole('button',{name:'Udostępnij agentowi',exact:true}).count(),0);
  const agent=page.getByRole('dialog',{name:'Interaktywny terminal',exact:true});
  assert.ok(await agent.isVisible());assert.ok(await agent.evaluate(el=>el.classList.contains('ssh-layout-dock')));
  await manual.locator('.xterm-helper-textarea').focus();await page.keyboard.type('manual-command');
  await page.waitForFunction(id=>window.__runtimeFixture.calls.some(c=>c.cmd==='ssh_terminal_input'&&c.args.id===id&&c.args.data==='m'),starts[1].id);
  assert.equal(await page.evaluate(id=>window.__runtimeFixture.calls.filter(c=>c.cmd==='ssh_terminal_input'&&c.args.id===id&&c.args.data==='m').length,starts[0].id),0);
  await page.screenshot({path:'.tools/ssh-duplicate-smoke.png',fullPage:true});
  await manual.getByRole('button',{name:'Ukryj terminal',exact:true}).click();
  await manual.waitFor({state:'hidden'});await page.waitForFunction(()=>Object.keys(window.__runtimeFixture.sessions).length===1);
  assert.ok(await agent.isVisible());await agent.getByRole('button',{name:'Przejmij klawiaturę',exact:true}).waitFor();
  await agent.getByRole('button',{name:'Odepnij terminal',exact:true}).click();
  const startArgs=`)
 .replace("call.cmd==='ssh_terminal_start').length),2)","call.cmd==='ssh_terminal_start').length),3)");
const scenario=new Module(__filename,module);scenario.filename=__filename;scenario.paths=module.paths;scenario._compile(source,__filename);

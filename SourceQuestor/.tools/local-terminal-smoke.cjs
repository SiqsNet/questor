// Smoke test UI terminala lokalnego (ssh_terminal.tsx w trybie local) z atrapą backendu.
// Sprawdza: jeden przycisk „Terminal” w czacie; w oknie wybór „Terminal lokalny · PowerShell 7” na liście sesji ukrywa pola SSH
// i uruchamia local_terminal_start; udostępnienie agentowi; przy udostępnionej sesji klawisze nie trafiają do powłoki,
// a odpowiedź emulatora na ESC[6n tak (PowerShell na nią czeka); karta ssh_session z terminal=pwsh („Wykonaj w terminalu”).
// Uruchomienie (Windows): node .tools\local-terminal-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/local-terminal-smoke.cjs (wymaga linuksowego node_modules, np. z .linux-build).
const {chromium}=require('../node_modules/playwright-core');
const {installDefaults}=require('./lib/tauri-mock.cjs');
const assert=require('node:assert/strict');
const executablePath=process.env.CPT_BROWSER||'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe';
(async()=>{
 const {createServer}=await import('vite');
 const server=await createServer({server:{host:'127.0.0.1',port:0,strictPort:false},logLevel:'error'});
 await server.listen();
 const browser=await chromium.launch({executablePath,headless:true});
 try {
  const page=await browser.newPage({viewport:{width:1440,height:1100}});const errors=[];page.on('pageerror',error=>errors.push(error.message));
  await installDefaults(page);await page.addInitScript(()=>{
   const now=new Date().toISOString();const callbacks={};const listeners={};let counter=0;
   const settings={proxy_url:'https://example.invalid',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:true,team_mode:false,team_rounds:1,team_concurrency:2,default_working_directory:'/tmp'};
   const conversation={id:'A',title:'Praca lokalna',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'local',provider:'claude'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const fixture={calls:[],sessions:{},messages:[{id:'U1',conversation_id:'A',role:'user',content:'Sprawdź dysk',status:'success',created_at:now}],
     emit:(name,payload)=>{for(const callback of listeners[name]||[])callback({event:name,id:1,payload});}};
   window.__localFixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}if(cmd==='plugin:event|unlisten')return;
    if(cmd==='local_terminal_start'){fixture.sessions[args.id]={owner:args.conversationId,output:args.output};setTimeout(()=>{args.output.onmessage({type:'output',bytes:Array.from(new TextEncoder().encode('PS /tmp> '))});args.output.onmessage({type:'ready'});},50);return;}
    if(cmd==='ssh_terminal_close'){fixture.sessions[args.id]?.output.onmessage({type:'exited',code:0});delete fixture.sessions[args.id];return;}
    if(['ssh_terminal_resize','ssh_terminal_input','ssh_terminal_share'].includes(cmd))return;
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations:[conversation],prompts:[],proxy_enabled:true,auto_approve_powershell:false,claude_code:null,active_conversation_id:null};
    if(cmd==='list_conversations')return args.archived?[]:[conversation];
    if(cmd==='get_messages')return JSON.parse(JSON.stringify(fixture.messages));
    if(cmd==='usage_summary')return usage;
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_events'||cmd==='context_policy')return cmd==='runtime_events'?[]:{context_tokens:262144,output_reserve:4096,system_reserve:2048};
    if(cmd==='runtime_tasks')return[];
    if(['list_documents','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory','mcp_status'].includes(cmd))return[];
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  await page.getByRole('button',{name:/Praca lokalna/}).first().click();
  const calls=(cmd)=>page.evaluate(name=>window.__localFixture.calls.filter(c=>c.cmd===name),cmd);
  // 1. Wybór powłoki i start.
  assert.equal(await page.getByRole('button',{name:/^Terminal lokalny/}).count(),0,'w czacie jest jeden przycisk Terminal');
  await page.getByRole('button',{name:'Terminal',exact:true}).click();
  const form=page.locator('.ssh-terminal-dialog:not([hidden])');
  await form.getByRole('combobox',{name:'Sesja terminala'}).selectOption('local:pwsh');
  assert.equal(await form.getByRole('textbox',{name:/Alias SSH|Host lub alias SSH/}).count(),0,'pola SSH ukryte przy terminalu lokalnym');
  await form.getByRole('button',{name:'Uruchom powłokę PowerShell 7'}).click();
  const dialog=page.getByRole('dialog',{name:'Interaktywny terminal lokalny'});
  await dialog.getByText('Terminal lokalny · PowerShell 7').waitFor();
  await dialog.getByText('Powłoka gotowa.').waitFor();
  const start=(await calls('local_terminal_start'))[0];
  assert.equal(start.args.shell,'pwsh');assert.equal(start.args.conversationId,'A');
  assert.equal((await calls('ssh_terminal_start')).length,0,'terminal lokalny nie uruchamia ssh');
  // 2. Udostępnienie agentowi: okno się chowa, przycisk pokazuje „dla agenta”.
  await dialog.getByRole('button',{name:'Udostępnij agentowi'}).click();
  await page.waitForFunction(()=>window.__localFixture.calls.some(c=>c.cmd==='ssh_terminal_share'&&c.args.conversationId==='A'));
  await page.getByRole('button',{name:'Terminal · dla agenta'}).click();
  await dialog.getByText('Udostępniono agentowi tej rozmowy. Klawiatura zablokowana.').waitFor();
  // 3. Klawiatura zablokowana, ale odpowiedź emulatora na zapytanie o kursor przechodzi.
  await dialog.locator('.xterm').click();
  await page.keyboard.type('ls');
  await page.waitForTimeout(300);
  const typed=(await calls('ssh_terminal_input')).filter(c=>!/^\x1b\[\d+;\d+R$/.test(c.args.data));
  assert.equal(typed.length,0,'klawisze nie trafiają do powłoki przy udostępnionej sesji: '+JSON.stringify(typed.map(c=>c.args.data)));
  await page.evaluate(()=>{const s=Object.values(window.__localFixture.sessions)[0];s.output.onmessage({type:'output',bytes:Array.from(new TextEncoder().encode('\x1b[6n'))});});
  await page.waitForFunction(()=>window.__localFixture.calls.some(c=>c.cmd==='ssh_terminal_input'&&/^\x1b\[\d+;\d+R$/.test(c.args.data)));
  // 4. Po uruchomieniu okno nie pokazuje formularza wyboru sesji (jedna sesja na rozmowę).
  assert.equal(await dialog.getByRole('combobox',{name:'Sesja terminala'}).count(),0);
  await page.getByRole('button',{name:'Ukryj terminal'}).click();
  // 5. Karta polecenia w terminalu lokalnym.
  await page.evaluate(()=>{const f=window.__localFixture;const now=new Date().toISOString();
   f.messages.push({id:'M2',conversation_id:'A',role:'assistant',content:'Sprawdzam dysk',status:'success',created_at:now,provider:'claude',
    action:{type:'ssh_session',terminal:'pwsh',id:'T1',explanation:'Wolne miejsce',script:'Get-PSDrive',working_directory:'/tmp',status:'pending_approval',stdout:'',stderr:'',exit_code:null}});
   f.emit('data_changed',null);});
  const card=page.locator('.action-card',{hasText:'Get-PSDrive'});
  await card.getByText('Terminal lokalny · PowerShell 7').waitFor();
  await card.getByRole('button',{name:'Wykonaj w terminalu'}).waitFor();
  assert.deepEqual(errors,[]);
  console.log('local-terminal-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

// Smoke test UI: terminal domyślnie dla agenta (13.11.2026). Wysłanie wiadomości w trybie Agent lokalny bez terminala
// otwiera terminal lokalny przypięty z prawej (dok), uruchamia powłokę, udostępnia ją rozmowie i dopiero potem wysyła wiadomość;
// rozmowa zwęża się obok (bez zasłaniania), kliknięcie w czat nie chowa terminala; drugi raz terminal się nie otwiera.
// Uruchomienie (Windows): node .tools\agent-terminal-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/agent-terminal-smoke.cjs (z kopii w .linux-build).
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
  const page=await browser.newPage({viewport:{width:1440,height:900}});const errors=[];page.on('pageerror',error=>errors.push(error.message));
  await installDefaults(page);await page.addInitScript(()=>{
   const now=new Date().toISOString();const callbacks={};const listeners={};let counter=0;
   const settings={proxy_url:'https://example.invalid',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:true,team_mode:false,team_rounds:1,team_concurrency:2,default_working_directory:'/tmp'};
   const conversation={id:'A',title:'Praca lokalna',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'local',provider:'claude'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const fixture={calls:[],sessions:{},messages:[{id:'U1',conversation_id:'A',role:'user',content:'Sprawdź dysk',status:'success',created_at:now}],
     emit:(name,payload)=>{for(const callback of listeners[name]||[])callback({event:name,id:1,payload});}};
   window.__agentFixture=fixture;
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
  const calls=cmd=>page.evaluate(c=>window.__agentFixture.calls.filter(x=>x.cmd===c).map(x=>x.args),cmd);
  const box=page.getByRole('textbox',{name:'Wiadomość do modelu'});
  await box.fill('Sprawdź wolne miejsce');await box.press('Enter');
  await page.waitForFunction(()=>window.__agentFixture.calls.some(c=>c.cmd==='send_message'));
  const order=await page.evaluate(()=>window.__agentFixture.calls.map(c=>c.cmd).filter(c=>['local_terminal_start','ssh_terminal_share','send_message'].includes(c)));
  assert.deepEqual(order.slice(0,3),['local_terminal_start','ssh_terminal_share','send_message'],'kolejność: start, udostępnienie, wysłanie: '+order);
  const start=(await calls('local_terminal_start'))[0];
  assert.equal(start.conversationId,'A');assert.ok(['bash','powershell'].includes(start.shell),start.shell);
  const dialog=page.locator('.ssh-terminal-dialog');
  await dialog.waitFor();
  assert.ok(await dialog.evaluate(el=>el.classList.contains('ssh-layout-dock')),'terminal przypięty z prawej');
  const geometry=await page.evaluate(()=>{const d=document.querySelector('.ssh-terminal-dialog').getBoundingClientRect();const c=document.querySelector('.composer-container').getBoundingClientRect();return {dockLeft:d.left,composerRight:c.right,docked:document.querySelector('.main').classList.contains('terminal-docked')};});
  assert.ok(geometry.docked&&geometry.composerRight<=geometry.dockLeft+1,'rozmowa obok terminala, bez zasłaniania: '+JSON.stringify(geometry));
  await page.locator('.chat-scroll').click({position:{x:50,y:50}});
  await page.waitForTimeout(300);
  assert.ok(await dialog.isVisible(),'kliknięcie w czat nie chowa przypiętego terminala');
  await box.fill('Druga wiadomość');await box.press('Enter');
  await page.waitForFunction(()=>window.__agentFixture.calls.filter(c=>c.cmd==='send_message').length===2);
  assert.equal((await calls('local_terminal_start')).length,1,'drugi raz terminal się nie otwiera');
  assert.deepEqual(errors,[]);
  console.log('agent-terminal-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

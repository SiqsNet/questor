// Smoke test UI: „Wykonaj zawsze” dla poleceń w sesji SSH i odczytów diagnostycznych (atrapa backendu window.__TAURI_INTERNALS__).
// Sprawdza: bez zgody nic nie wykonuje się samo; „Wykonaj zawsze” na karcie SSH zatwierdza kolejne karty SSH i diagnostyczne;
// ponad 25 kroków, kolejne tury, widoczny terminal, restart, izolacja czatów i wyłączenie zgody.
// Uruchomienie (Windows): node .tools\auto-approve-ui-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/auto-approve-ui-smoke.cjs (wymaga linuksowego node_modules, np. z .linux-build).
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
   const conversation={id:'A',title:'SSH fixture',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'local',provider:'claude'};
   const other={...conversation,id:'B',title:'Other fixture'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const card=(n,type)=>({id:'M'+n,conversation_id:'A',role:'assistant',content:'Krok '+n,status:'success',created_at:now,provider:'claude',
     action:{type,id:'T'+n,explanation:'Krok '+n,script:type==='diagnostics'?JSON.stringify({kind:'read_files',root:'/',paths:['/etc/hostname']}):type==='browser_click'?'page\n#button-'+n:'uptime # '+n,
       working_directory:'/tmp',status:'pending_approval',stdout:'',stderr:'',exit_code:null}});
   const fixture={calls:[],next:null,card,otherMessages:[],failId:null,messages:[{id:'U1',conversation_id:'A',role:'user',content:'Zdiagnozuj serwer',status:'success',created_at:now},card(1,'ssh_session')],
     emit:(name,payload)=>{for(const callback of listeners[name]||[])callback({event:name,id:1,payload});}};
   window.__autoFixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}if(cmd==='plugin:event|unlisten')return;
    if(cmd==='local_terminal_start'){setTimeout(()=>args.output.onmessage({type:'ready'}),50);return;}
    if(cmd==='message_diagnostics')return{message_id:args.id,status:'success',content:'AI Proxy nie ukończył tej tury.',limit:100,events:args.id==='NOTICE-EMPTY'?[]:[{timestamp:now,provider:'proxy',action:'request',status:'error',message:'HTTP 429: Przekroczono limit dostawcy.',details:{model:'fixture-model',error_type:'rate_limit',http_status:429,duration_ms:1234,request_id:'fixture-request-id'}},{timestamp:now,provider:'agent',action:'fallback',status:'started',message:'Dostawca zapasowy przejmuje analizę',details:{source_provider:'proxy',provider:'openai',model:'fixture-backup',cause_type:'rate_limit',cause:'HTTP 429: Przekroczono limit dostawcy.'}}]};
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations:[conversation,other],prompts:[],proxy_enabled:true,auto_approve_powershell:false,conversation_auto_approvals:JSON.parse(localStorage.getItem('fixture-approvals')||'[]'),claude_code:null,active_conversation_id:null};
    if(cmd==='set_conversation_auto_approve'){const ids=new Set(JSON.parse(localStorage.getItem('fixture-approvals')||'[]'));if(args.enabled)ids.add(args.id);else ids.delete(args.id);localStorage.setItem('fixture-approvals',JSON.stringify([...ids]));return;}
    if(cmd==='list_conversations')return args.archived?[]:[conversation,other];
    if(cmd==='get_messages')return (args.conversationId==='B'?fixture.otherMessages:fixture.messages).map(m=>JSON.parse(JSON.stringify(m)));
    if(cmd==='send_message'){fixture.messages.push({id:'U2',conversation_id:'A',role:'user',content:args.prompt,status:'success',created_at:now},card(41,'ssh_session'));fixture.emit('data_changed',null);return;}
    if(cmd==='usage_summary')return usage;
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_events'||cmd==='context_policy')return cmd==='runtime_events'?[]:{context_tokens:262144,output_reserve:4096,system_reserve:2048};
    if(cmd==='runtime_tasks')return[];
    if(cmd==='approve_action'||cmd==='reject_action'){
     if(fixture.failId===args.id)throw new Error('Fixture approval failure');
     const m=fixture.messages.find(m=>m.action&&m.action.id===args.id);m.action.status=cmd==='approve_action'?'success':'rejected';m.action.exit_code=0;m.action.stdout='ok';
     const n=fixture.messages.filter(m=>m.action).length+1;
     // Kolejna karta: najpierw przeplot SSH/diagnostyka, a na życzenie testu kliknięcie w przeglądarce.
     const type=fixture.next??(n%2?'ssh_session':'diagnostics');fixture.next=null;
     if(n<=40)fixture.messages.push(card(n,type));
     fixture.emit('data_changed',null);return;
    }
    if(['list_documents','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory','mcp_status'].includes(cmd))return[];
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  await page.getByRole('button',{name:/SSH fixture/}).first().click();
  const approvals=()=>page.evaluate(()=>window.__autoFixture.calls.filter(c=>c.cmd==='approve_action').map(c=>c.args.id));
  const first=page.locator('.action-card',{hasText:'uptime # 1'});
  await first.getByRole('button',{name:'Wykonaj w sesji SSH',exact:true}).waitFor();
  // Bez zgody nic nie rusza samo.
  await page.waitForTimeout(800);
  assert.deepEqual(await approvals(),[]);
  // Jedno kliknięcie obejmuje ponad 25 kroków, bez duplikatów.
  await first.getByRole('button',{name:'Wykonaj zawsze',exact:true}).click();
  await page.waitForFunction(()=>window.__autoFixture.calls.filter(c=>c.cmd==='approve_action').length===40,null,{timeout:30000});
  const ids=await approvals();
  assert.equal(new Set(ids).size,40,'każda karta zatwierdzona dokładnie raz');
  // Diagnostyka też zatwierdzana automatycznie (karty parzyste to read_files).
  assert.ok(ids.includes('T2')&&ids.includes('T4'),'odczyty diagnostyczne zatwierdzone automatycznie');
  const box=page.getByRole('textbox',{name:'Wiadomość do modelu'});
  await box.fill('Druga tura');await page.getByRole('button',{name:'Wyślij wiadomość',exact:true}).waitFor();
  await page.waitForFunction(()=>!document.querySelector('button[aria-label="Wyślij wiadomość"]')?.disabled);
  await box.press('Enter');
  await page.waitForFunction(()=>window.__autoFixture.calls.some(c=>c.cmd==='approve_action'&&c.args.id==='T41')).catch(async e=>{console.log(await page.evaluate(()=>({calls:window.__autoFixture.calls.slice(-20),tail:document.body.innerText.slice(-1800)})));throw e;});
  // Otwarcie terminala nie wyłącza zgody; widoczny terminal nie blokuje automatu.
  await page.locator('.ssh-terminal-dialog').waitFor();
  await page.locator('.ssh-terminal-dialog').getByRole('button',{name:'Ukryj terminal',exact:true}).click();
  await page.getByRole('button',{name:/^Terminal(?: · dla agenta)?$/}).click();
  await page.locator('.ssh-terminal-dialog').waitFor();
  async function inject(n,type,extra={}){await page.evaluate(({n,type,extra})=>{const f=window.__autoFixture;const m=f.card(n,type);Object.assign(m.action,extra);f.messages.push(m);f.emit('data_changed',null);},{n,type,extra});}
  await inject(42,'ssh_session');
  await page.waitForFunction(()=>window.__autoFixture.calls.some(c=>c.cmd==='approve_action'&&c.args.id==='T42'));
  for(const [n,type] of [[43,'browser_click'],[44,'claude_code_tool'],[45,'codex_tool'],[46,'app_config'],[47,'delegate']]){
    await inject(n,type);await page.waitForFunction(id=>window.__autoFixture.calls.some(c=>c.cmd==='approve_action'&&c.args.id===id),'T'+n);
  }
  // Błąd pojedynczej karty nie cofa zgody i nie zapętla prób zatwierdzenia.
  await page.evaluate(()=>{window.__autoFixture.failId='T48';});await inject(48,'diagnostics');
  await page.waitForFunction(()=>window.__autoFixture.calls.some(c=>c.cmd==='approve_action'&&c.args.id==='T48'));
  await page.waitForTimeout(600);
  assert.equal((await approvals()).filter(id=>id==='T48').length,1);
  await page.evaluate(()=>{const f=window.__autoFixture;f.messages.find(m=>m.action?.id==='T48').action.status='error';});
  await inject(49,'diagnostics');await page.waitForFunction(()=>window.__autoFixture.calls.some(c=>c.cmd==='approve_action'&&c.args.id==='T49'));
  // Pytanie o odpowiedź nigdy nie dostaje pustej automatycznej zgody.
  await inject(50,'codex_tool',{script:JSON.stringify({tool_name:'Pytanie',request_kind:'question',input:{questions:[{id:'q',question:'Który serwer?'}]}})});
  await page.waitForTimeout(600);assert.ok(!(await approvals()).includes('T50'));
  await page.reload();await page.getByRole('button',{name:/SSH fixture/}).first().click();
  await page.waitForFunction(()=>window.__autoFixture.calls.filter(c=>c.cmd==='approve_action').length===40,null,{timeout:30000});
  // Zgoda czatu A nie obejmuje czatu B.
  await page.getByRole('button',{name:/Other fixture/}).first().click();
  await page.evaluate(()=>{const f=window.__autoFixture;const m=f.card(99,'ssh_session');m.conversation_id='B';f.otherMessages.push(m);f.emit('data_changed',null);});
  await page.locator('.action-card.awaiting').waitFor();await page.waitForTimeout(600);assert.ok(!(await approvals()).includes('T99'));
  await page.getByRole('button',{name:/SSH fixture/}).first().click();
  await page.locator('.always-approve-note').getByRole('button',{name:'Wyłącz',exact:true}).click();
  await inject(51,'ssh_session');await page.locator('.action-card.awaiting').waitFor();await page.waitForTimeout(600);assert.ok(!(await approvals()).includes('T51'));
  await page.reload();await page.getByRole('button',{name:/SSH fixture/}).first().click();
  await page.locator('.action-card.awaiting').waitFor();await page.waitForTimeout(600);assert.deepEqual(await approvals(),[]);
  // Szczegóły powodu zmiany modelu: hover, pełna diagnostyka, Escape i brak starych logów.
  await page.evaluate(()=>{const f=window.__autoFixture;for(const id of ['NOTICE','NOTICE-EMPTY'])f.messages.push({id,conversation_id:'A',role:'notice',content:id==='NOTICE'?'Próba przejęcia przez OpenAI.':'Starszy komunikat bez logów.',status:'success',created_at:new Date().toISOString()});f.emit('data_changed',null);});
  const info=page.locator('.provider-notice',{hasText:'Próba przejęcia przez OpenAI.'}).getByRole('button');
  await info.hover();const details=page.getByRole('region',{name:'Dlaczego tura została przerwana lub zmieniono modelu?'});
  const panel=page.locator('.turn-info-panel:popover-open');await panel.getByText('HTTP 429: Przekroczono limit dostawcy.',{exact:true}).waitFor();
  await panel.getByText('Pełne szczegóły techniczne',{exact:true}).first().click();
  assert.ok((await panel.innerText()).includes('fixture-request-id'));
  assert.ok((await panel.innerText()).includes('fixture-backup'));
  await page.screenshot({path:'.tools/turn-info-smoke.png',fullPage:true});
  await info.focus();await page.keyboard.press('Escape');await panel.waitFor({state:'hidden'});
  await page.locator('.provider-notice',{hasText:'Starszy komunikat bez logów.'}).getByRole('button').hover();
  await page.locator('.turn-info-panel:popover-open').getByText(/Brak zachowanych logów/).waitFor();
  assert.deepEqual(errors,[]);
  console.log('auto-approve-ui-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

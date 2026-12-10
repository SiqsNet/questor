// Smoke test UI integracji Claude Code z atrapą backendu (window.__TAURI_INTERNALS__).
// Uruchomienie (Windows): node .tools\claude-code-ui-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/claude-code-ui-smoke.cjs (wymaga linuksowego node_modules, np. z .linux-build).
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
   const claudeCode={enabled:true,platform:'auto',binary:'',model:'claude-opus-5-5',effort:'high',permission_mode:'manual',allowed_tools:[],add_dirs:[],max_budget_usd:5,timeout_minutes:30,system_append:''};
   const conversation={id:'A',title:'Claude Code fixture',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'chat',provider:'claude_code'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const card=(id,status,command)=>({id:'M'+id,conversation_id:'A',role:'assistant',content:'Claude Code chce użyć narzędzia Bash.',status:'success',created_at:now,provider:'claude_code',
     action:{type:'claude_code_tool',id,explanation:'Claude Code: Bash',script:JSON.stringify({tool_name:'Bash',input:{command},tool_use_id:'tu_'+id}),working_directory:'/tmp',status,stdout:'',stderr:'',exit_code:null}});
   const fixture={calls:[],autoApprove:false,messages:[{id:'U1',conversation_id:'A',role:'user',content:'Pokaż pliki',status:'success',created_at:now},card('C1','pending_approval','ls -la')],
     emit:(name,payload)=>{for(const callback of listeners[name]||[])callback({event:name,id:1,payload});}};
   window.__claudeFixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations:[conversation],prompts:[],proxy_enabled:true,auto_approve_powershell:fixture.autoApprove,claude_code:claudeCode,active_conversation_id:fixture.sending?'A':null};
    if(cmd==='claude_code_config')return claudeCode;
    if(cmd==='list_conversations')return args.archived?[]:[conversation];
    if(cmd==='get_messages')return fixture.messages.map(m=>JSON.parse(JSON.stringify(m)));
    if(cmd==='usage_summary')return usage;
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_tasks'&&fixture.delegate)return[{id:'D1',parent_task_id:null,conversation_id:'A',worker_conversation_id:'W',mode:'delegate',agent:'claude_code',cost_usd:0.12,title:'Zlecenie · Claude Code · Uruchom testy',status:'running',created_at:now,updated_at:now,result:'',error:null}];
    if(cmd==='runtime_events'||cmd==='context_policy')return cmd==='runtime_events'?[]:{context_tokens:32768,output_reserve:4096,system_reserve:2048};
    if(cmd==='cancel_background_task'){fixture.cancelled=args.taskId;return;}
    if(cmd==='runtime_tasks')return fixture.sending?[{id:'F1',parent_task_id:null,conversation_id:'A',mode:'foreground',title:'Claude Code',status:'running',created_at:now,updated_at:now,result:'',error:null}]:[];
    if(cmd==='send_message'){fixture.sending=true;return new Promise(()=>{});}
    if(cmd==='steer_task')return;
    if(cmd==='approve_action'||cmd==='reject_action'){
     const m=fixture.messages.find(m=>m.action&&m.action.id===args.id);m.action.status=cmd==='approve_action'?'success':'rejected';
     const n=fixture.messages.filter(m=>m.action).length;
     if(fixture.autoApprove&&n<30)fixture.messages.push(card('C'+(n+1),'pending_approval','echo '+(n+1)));
     fixture.emit('data_changed',null);return;
    }
    if(['list_documents','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory'].includes(cmd))return[];
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  await page.getByRole('button',{name:/Claude Code fixture/}).first().click();
  const first=page.locator('.claude-code-card').first();
  await first.getByText('Claude Code · Bash').waitFor();
  await first.getByText('ls -la').waitFor();
  await first.getByRole('button',{name:'Wykonaj',exact:true}).click();
  await page.waitForFunction(()=>window.__claudeFixture.calls.some(c=>c.cmd==='approve_action'&&c.args.id==='C1'));
  // Odmowa z powodem trafia do backendu.
  await page.evaluate(()=>{const f=window.__claudeFixture;const now=new Date().toISOString();f.messages.push({id:'MC2',conversation_id:'A',role:'assistant',content:'x',status:'success',created_at:now,provider:'claude_code',action:{type:'claude_code_tool',id:'C2',explanation:'Claude Code: Bash',script:JSON.stringify({tool_name:'Bash',input:{command:'rm -rf build'}}),working_directory:'/tmp',status:'pending_approval',stdout:'',stderr:'',exit_code:null}});f.emit('data_changed',null);});
  const second=page.locator('.claude-code-card',{hasText:'rm -rf build'});
  await second.getByRole('textbox',{name:'Powód odrzucenia'}).fill('nie teraz');
  await second.getByRole('button',{name:'Odrzuć',exact:true}).click();
  await page.waitForFunction(()=>window.__claudeFixture.calls.some(c=>c.cmd==='reject_action'&&c.args.id==='C2'&&c.args.reason==='nie teraz'));
  // Zadanie 9: dostawca Claude Code w selektorze, bez przełącznika trybu; Enter w trakcie pracy wysyła korektę (steer_task).
  assert.equal(await page.getByRole('group',{name:'Tryb pracy'}).count(),0);
  assert.equal(await page.getByRole('combobox',{name:'Dostawca AI'}).locator('option[value="claude_code"]').count(),1);
  const box=page.getByRole('textbox',{name:'Wiadomość do modelu'});
  await box.fill('Pierwsze zadanie');await box.press('Enter');
  await page.waitForFunction(()=>window.__claudeFixture.calls.some(c=>c.cmd==='send_message'));
  await box.fill('Skup się na testach');await box.press('Enter');
  await page.waitForFunction(()=>window.__claudeFixture.calls.some(c=>c.cmd==='steer_task'&&c.args.taskId==='F1'&&c.args.message==='Skup się na testach'));
  assert.equal(await page.evaluate(()=>window.__claudeFixture.calls.filter(c=>c.cmd==='send_message').length),1,'korekta nie jest nową wiadomością');
  // Zadanie 12: zlecenie w panelu Zadania AI z agentem i kosztem; Zatrzymaj woła cancel_background_task.
  await page.evaluate(()=>{window.__claudeFixture.delegate=true;window.__claudeFixture.sending=false;});
  await page.getByRole('button',{name:'Zadania AI',exact:true}).click();
  const panel=page.getByRole('region',{name:'Zadania AI i oś czasu'});await panel.waitFor();
  await panel.getByText(/Zlecenie · Claude Code/).first().waitFor();
  await panel.getByText(/0,12 USD/).first().waitFor();
  await panel.getByRole('button',{name:/Zlecenie · Claude Code · Uruchom testy/}).first().click();
  await panel.getByRole('button',{name:'Zatrzymaj',exact:true}).click();
  await page.waitForFunction(()=>window.__claudeFixture.cancelled==='D1');
  // TODO: scenariusz pauzy automatu po 25 krokach (atrapa musi ustawić auto_approve_powershell bez przeładowania strony).
  assert.deepEqual(errors,[]);
  console.log('claude-code-ui-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

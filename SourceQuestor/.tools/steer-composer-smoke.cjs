// Smoke test UI (22.11.2026): korekta w trakcie pracy agenta. Gdy agent czeka na zgodę (albo pracuje) w trybie lokalnym, Enter wysyła wiadomość
// do zadania (steer_task, karta zgody zostaje odrzucona), a nie do kolejki do końca pracy; bez zadania pierwszoplanowego wiadomość idzie do kolejki.
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/steer-composer-smoke.cjs (z kopii z linuksowym node_modules).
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
   window.__autoFixture=fixture;fixture.tasks=[{id:'T1',parent_task_id:null,conversation_id:'A',mode:'foreground',title:'Praca w czacie',status:'waiting_approval',created_at:now,updated_at:now,result:'',error:null}];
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
    if(cmd==='runtime_tasks')return fixture.tasks.filter(t=>!args.conversationId||t.conversation_id===args.conversationId).map(t=>({...t}));
    if(cmd==='steer_task'){const t=fixture.tasks.find(t=>t.id===args.taskId);if(t)t.status='steering';const m=fixture.messages.find(m=>m.action&&m.action.status==='pending_approval');if(m)m.action.status='rejected';fixture.messages.push({id:'U9',conversation_id:'A',role:'user',content:args.message,status:'success',created_at:now});fixture.emit('data_changed',null);return;}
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
  await page.locator('.action-card',{hasText:'uptime # 1'}).waitFor();
  const input=page.getByRole('textbox',{name:'Wiadomość do modelu',exact:true});
  const calls=name=>page.evaluate(n=>window.__autoFixture.calls.filter(c=>c.cmd===n),name);
  // Karta czeka na zgodę, a użytkownik pisze korektę: Enter wysyła ją do zadania (steering), a nie do kolejki.
  assert.match(await input.getAttribute('placeholder'),/napisz korektę/);
  await input.fill('Sprawdź najpierw logi nginx');
  await page.getByText('korekta zadania',{exact:false}).first().waitFor();
  await input.press('Enter');
  await page.waitForFunction(()=>window.__autoFixture.calls.some(c=>c.cmd==='steer_task'&&c.args.taskId==='T1'&&c.args.message==='Sprawdź najpierw logi nginx'));
  assert.equal((await calls('send_message')).length,0,'korekta nie idzie jako nowa tura');
  await page.getByText('Sprawdź najpierw logi nginx',{exact:true}).first().waitFor();
  assert.equal(await input.inputValue(),'','pole wyczyszczone po wysłaniu korekty');
  // Bez zadania pierwszoplanowego (np. karta z poprzedniej tury) wiadomość nie ginie: trafia do kolejki.
  await page.evaluate(()=>{const f=window.__autoFixture;f.tasks=[];f.calls.length=0;f.messages.push(f.card(7,'ssh_session'));f.emit('data_changed',null);});
  await page.locator('.action-card',{hasText:'uptime # 7'}).waitFor();
  await input.fill('Druga wiadomość');
  await input.press('Enter');
  await page.waitForFunction(()=>true);
  await page.getByText('Druga wiadomość',{exact:true}).first().waitFor();
  assert.equal((await calls('steer_task')).length,0);
  assert.equal((await calls('send_message')).length,0,'karta czeka, więc wiadomość czeka w kolejce');
  assert.deepEqual(errors,[]);
  console.log('steer-composer-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exitCode=1;});

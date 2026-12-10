// Smoke test UI podglądu pracy Claude Code na żywo (claude_code_live.tsx) z atrapą backendu.
// Sprawdza: pasek ze spinnerem, fazą, krokiem i bieżącym narzędziem przy karcie zlecenia; ostrzeżenie o braku sygnału;
// zakładki Rozmowa i JSON (raw tylko na żądanie); Zatrzymaj; link do rozmowy roboczej; stan po zakończeniu; pasek w rozmowie z dostawcą Claude Code.
// Uruchomienie (Windows): node .tools\claude-code-live-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/claude-code-live-smoke.cjs (wymaga linuksowego node_modules, np. z .linux-build).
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
   const conversations=[{id:'A',title:'Orkiestrator',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'local',provider:'claude'},
     {id:'B',title:'Bezpośrednio Claude Code',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'chat',provider:'claude_code'}];
   const worker={id:'W',title:'Zlecenie robocze',updated_at:now,pinned:false,archived:true,working_directory:'/tmp',mode:'chat',provider:'claude_code'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const delegateCard={id:'MD',conversation_id:'A',role:'assistant',content:'Zlecam diagnostykę.',status:'success',created_at:now,provider:'claude',
     action:{type:'delegate',id:'D1',explanation:'Zlecenie',script:JSON.stringify({agent:'claude_code',task:'Sprawdź kontener owncloud',working_directory:'/tmp',context:''}),working_directory:'/tmp',status:'running',stdout:'',stderr:'',exit_code:null}};
   const base=Date.now();
   const fixture={calls:[],cancelled:null,silentMs:2000,phase:'tool',running:true,startedMs:base-75000,
     messages:{A:[{id:'U1',conversation_id:'A',role:'user',content:'Zleć Claude Code diagnostykę',status:'success',created_at:now},delegateCard],B:[],W:[]},
     emit:(name,payload)=>{for(const callback of listeners[name]||[])callback({event:name,id:1,payload});}};
   const snapshot=(args)=>{
    const t=Date.now();
    return {task_id:'TASK1',conversation_id:args.conversationId==='B'?'B':'A',worker_conversation_id:args.conversationId==='B'?'B':'W',tool_run_id:args.conversationId==='B'?null:'D1',delegate:args.conversationId!=='B',
     phase:fixture.phase,running:fixture.running,model:'claude-opus-5-5',steps:3,current:fixture.running?'Bash docker ps -a':'',message:fixture.running?'':'Zakończono · tur: 4',cost_usd:fixture.running?null:0.12,
     started_ms:base-75000,updated_ms:t-fixture.silentMs,now_ms:t,raw_total:42,
     transcript:[{kind:'info',text:'Połączono · model claude-opus-5-5',at_ms:t},{kind:'text',text:'Sprawdzam kontenery.',at_ms:t},{kind:'tool',name:'Bash',summary:'docker ps -a',input:'{\n  "command": "docker ps -a"\n}',at_ms:t},{kind:'result',ok:true,text:'owncloud Exited (137)',at_ms:t}],
     ...(args.raw?{raw:['{"type":"system","subtype":"init"}','{"type":"assistant","message":{"content":[{"type":"text","text":"Sprawdzam kontenery."}]}}']}:{})};
   };
   window.__liveFixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations,prompts:[],proxy_enabled:true,auto_approve_powershell:false,claude_code:claudeCode,active_conversation_id:null};
    if(cmd==='claude_code_config')return claudeCode;
    if(cmd==='list_conversations')return args.archived?[worker]:conversations;
    if(cmd==='get_messages')return JSON.parse(JSON.stringify(fixture.messages[args.conversationId??args.id]??fixture.messages.A));
    if(cmd==='claude_code_live')return snapshot(args);
    if(cmd==='cancel_background_task'){fixture.cancelled=args.taskId;return;}
    if(cmd==='usage_summary')return usage;
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_events'||cmd==='context_policy')return cmd==='runtime_events'?[]:{context_tokens:262144,output_reserve:4096,system_reserve:2048};
    if(cmd==='runtime_tasks')return[];
    if(['list_documents','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory','mcp_status'].includes(cmd))return[];
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  await page.getByRole('button',{name:/Orkiestrator/}).first().click();
  const card=page.locator('.claude-code-card',{hasText:'Sprawdź kontener owncloud'});
  await card.getByText('W toku').waitFor();
  const live=card.getByRole('status',{name:'Postęp pracy Claude Code'});
  await live.getByText('Claude Code wykonuje narzędzie').waitFor();
  assert.equal(await live.locator('.spin').count(),1,'spinner w trakcie pracy');
  await live.getByText('docker ps -a').first().waitFor();
  const meta=await live.locator('.cc-live-meta').innerText();
  const elapsed=meta.match(/^(\d+):(\d{2}) · krok 3 · claude-opus-5-5$/);
  assert.ok(elapsed,meta);
  const expectedSeconds=await page.evaluate(()=>Math.floor((Date.now()-window.__liveFixture.startedMs)/1000));
  assert.ok(Math.abs(Number(elapsed[1])*60+Number(elapsed[2])-expectedSeconds)<=3,meta);
  assert.equal(await live.locator('.cc-live-stale').count(),0);
  // Brak sygnału ponad 60 s.
  await page.evaluate(()=>{window.__liveFixture.silentMs=75000;});
  await live.getByText(/brak sygnału od 7\d s/).waitFor();
  // Podgląd rozmowy i JSON (raw dopiero po wybraniu zakładki).
  assert.ok(!(await page.evaluate(()=>window.__liveFixture.calls.some(c=>c.cmd==='claude_code_live'&&c.args.raw))),'raw nie jest pobierany bez potrzeby');
  await live.locator('.cc-live-toggle',{hasText:'rozwiń'}).waitFor();
  assert.equal(await live.locator('.cc-live-chevron').count(),1,'strzałka przy podglądzie');
  await live.getByText(/Podgląd pracy \(4\)/).click();
  await live.locator('.cc-live-toggle',{hasText:'zwiń'}).waitFor();
  await live.getByText('Sprawdzam kontenery.').waitFor();
  await live.getByText('owncloud Exited (137)',{exact:false}).count();
  await live.getByRole('tab',{name:'JSON (42)'}).click();
  await live.locator('.cc-live-json',{hasText:'"subtype":"init"'}).waitFor();
  assert.ok(await page.evaluate(()=>window.__liveFixture.calls.some(c=>c.cmd==='claude_code_live'&&c.args.raw===true&&c.args.toolRunId==='D1')));
  await live.getByRole('button',{name:'Otwórz rozmowę roboczą'}).waitFor();
  // Zatrzymaj zlecenie.
  await live.getByRole('button',{name:'Zatrzymaj'}).click();
  await page.waitForFunction(()=>window.__liveFixture.cancelled==='TASK1');
  // Koniec pracy: bez spinnera, z kosztem.
  await page.evaluate(()=>{const f=window.__liveFixture;f.running=false;f.phase='finished';f.silentMs=0;});
  await live.getByText('Claude Code zakończył pracę').waitFor();
  assert.equal(await live.locator('.spin').count(),0);
  await live.getByText(/0,12 USD/).waitFor();
  // Rozmowa bezpośrednio z dostawcą Claude Code: pasek pod wiadomościami (wg rozmowy), bez przycisku Zatrzymaj zlecenia.
  await page.evaluate(()=>{const f=window.__liveFixture;f.running=true;f.phase='thinking';});
  await page.getByRole('button',{name:/Bezpośrednio Claude Code/}).first().click();
  const chatLive=page.locator('.chat-content').getByRole('status',{name:'Postęp pracy Claude Code'});
  await chatLive.getByText('Claude Code myśli').waitFor();
  assert.ok(await page.evaluate(()=>window.__liveFixture.calls.some(c=>c.cmd==='claude_code_live'&&c.args.conversationId==='B')));
  assert.equal(await chatLive.getByRole('button',{name:'Zatrzymaj'}).count(),0);
  // Faza „thinking” nie może dziedziczyć stylu wskaźnika .thinking (układ w poziomie, panel poza kolumną) — zgłoszenie 13.11.2026.
  const layout=await chatLive.evaluate(el=>{const box=document.querySelector('.chat-content').getBoundingClientRect();const r=el.getBoundingClientRect();return {display:getComputedStyle(el).display,right:r.right,limit:box.right,height:r.height};});
  assert.notEqual(layout.display,'flex','panel w fazie thinking ułożony w poziomie: '+JSON.stringify(layout));
  assert.ok(layout.right<=layout.limit+1&&layout.height<200,'panel poza kolumną albo za wysoki: '+JSON.stringify(layout));
  // Rozmowa z Claude Code: przycisk Terminal i podpowiedź o udostępnieniu sesji.
  await page.getByRole('button',{name:/^Terminal/}).first().waitFor();
  // Podpowiedź jest w dymku ikony ⓘ w pasku kompozytora (od 13.11.2026).
  await page.locator('.composer-hint[title*="Aby pracował na serwerze albo w Twoim terminalu, otwórz Terminal (SSH albo lokalny)"]').waitFor();
  assert.deepEqual(errors,[]);
  console.log('claude-code-live-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

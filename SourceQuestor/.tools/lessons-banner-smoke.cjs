// Smoke test UI (22.11.2026): baner wniosków z zadania autonomicznego ma „Przejrzyj wnioski”, „Akceptuj” i „Odrzuć”.
// „Akceptuj” zapisuje propozycje od razu, bez okna (task_lessons_draft → task_lessons_save, puste wpisy pomijane), a przy niekompletnych
// propozycjach pokazuje komunikat zamiast zapisu. „Przejrzyj wnioski” nadal otwiera okno, „Odrzuć” wola task_lessons_dismiss.
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/lessons-banner-smoke.cjs (z kopii z linuksowym node_modules).
const {installDefaults,startApp}=require('./lib/tauri-mock.cjs');
const assert=require('node:assert/strict');
(async()=>{
 const app=await startApp({viewport:{width:1280,height:900}});
 const {page,errors}=app;
 try {
  await installDefaults(page);await page.addInitScript(()=>{
   const now=new Date().toISOString();const callbacks={},listeners={};let counter=0;
   const settings={proxy_url:'https://example.invalid',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:true,default_working_directory:'/tmp'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const conversation={id:'A',title:'Zadanie z wnioskami',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'local',provider:'claude'};
   const fixture={calls:[],pending:['T1'],drafts:[{title:'Limity nginx',content:'Sytuacja: 502. Zwiększ proxy_read_timeout.'},{title:'',content:'bez tytułu'}]};
   window.__fixture=fixture;
   window.__emit=(event,payload)=>(listeners[event]||[]).forEach(cb=>cb({event,id:0,payload}));
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:(event)=>{listeners[event]=[];}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}
    if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations:[conversation],prompts:[],proxy_enabled:true,auto_approve_powershell:false,claude_code:null,active_conversation_id:'A'};
    if(cmd==='list_conversations')return args.archived?[]:[conversation];
    if(cmd==='get_messages')return[{id:'M1',conversation_id:'A',role:'user',content:'Zadanie',status:'success',created_at:now}];
    if(cmd==='usage_summary')return usage;
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_tasks'||cmd==='runtime_events')return[];
    if(cmd==='task_lessons_pending')return[...fixture.pending];
    if(cmd==='task_lessons_draft')return JSON.parse(JSON.stringify(fixture.drafts));
    if(cmd==='task_lessons_save'){fixture.pending=[];return args.lessons.length;}
    if(cmd==='task_lessons_dismiss'){fixture.pending=[];return;}
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto(app.url);
  await page.getByText('Zadanie z wnioskami',{exact:true}).first().click();
  const banner=page.locator('.autonomy-banner').filter({has:page.getByRole('button',{name:'Przejrzyj wnioski',exact:true})});
  await banner.getByRole('button',{name:'Przejrzyj wnioski',exact:true}).waitFor();
  await banner.getByRole('button',{name:'Akceptuj',exact:true}).waitFor();
  await banner.getByRole('button',{name:'Odrzuć',exact:true}).waitFor();
  // Akceptuj bez okna: zapisuje tylko kompletne wnioski.
  await banner.getByRole('button',{name:'Akceptuj',exact:true}).click();
  await page.getByText('Zapisano wnioski z zadania: 1.',{exact:true}).waitFor();
  assert.equal(await page.getByRole('dialog').count(),0,'bez okna');
  const saved=await page.evaluate(()=>window.__fixture.calls.find(c=>c.cmd==='task_lessons_save').args);
  assert.deepEqual(saved,{taskId:'T1',lessons:[{title:'Limity nginx',content:'Sytuacja: 502. Zwiększ proxy_read_timeout.'}]});
  await page.waitForFunction(()=>![...document.querySelectorAll('.autonomy-banner')].some(el=>/Przejrzyj wnioski/.test(el.textContent||'')));
  // Niekompletne propozycje: komunikat zamiast zapisu.
  await page.evaluate(()=>{const f=window.__fixture;f.calls.length=0;f.pending=['T2'];f.drafts=[{title:'Tylko tytuł',content:''}];window.__emit('data_changed',null);});
  await page.getByRole('button',{name:'Akceptuj',exact:true}).click();
  await page.getByRole('alert').filter({hasText:'niekompletne'}).waitFor();
  assert.equal(await page.evaluate(()=>window.__fixture.calls.some(c=>c.cmd==='task_lessons_save')),false);
  // Przejrzyj otwiera okno, Odrzuć wola dismiss.
  await page.getByRole('button',{name:'Przejrzyj wnioski',exact:true}).click();
  await page.getByRole('dialog').waitFor();
  await page.getByRole('button',{name:'Anuluj',exact:true}).click();
  await page.getByRole('dialog').waitFor({state:'hidden'});
  await page.getByRole('button',{name:'Odrzuć',exact:true}).click();
  await page.waitForFunction(()=>window.__fixture.calls.some(c=>c.cmd==='task_lessons_dismiss'&&c.args.taskId==='T2'));
  assert.deepEqual(errors,[]);
  console.log('lessons-banner-smoke: OK');
 } finally { await app.close(); }
})().catch(error=>{console.error(error);process.exitCode=1;});

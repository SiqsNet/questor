// Smoke test UI (22.11.2026): powiadomienia aplikacji w prawym górnym rogu i przywracanie uszkodzonych ustawień autonomii.
// Sprawdza: karty z błędem/ostrzeżeniem/info pojawiają się w prawym górnym rogu, błąd ma role=alert, zamknięcie woła notice_dismiss,
// nowe powiadomienie z tym samym kluczem zastępuje stare (bez dubla), zdarzenie app_notice_dismissed zdejmuje kartę, info znika samo,
// a formularz trybu autonomicznego przy uszkodzonych ustawieniach pokazuje komunikat i przycisk „Przywróć ustawienia domyślne”.
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/notices-ui-smoke.cjs (z kopii z linuksowym node_modules).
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
   const notice=(key,level,title,text)=>({key,level,source:'jobs',title,text,created_at:now});
   const defaults={default_enabled:false,max_steps:40,max_minutes:30,max_cost_usd:2,max_consecutive_failures:3,duplicate_hints:1,model_call_timeout_seconds:180,auto_diagnostics:true,auto_shell:true,auto_ssh:false,auto_browser:false,confirm_destructive:true,compress_enabled:true,compress_at_percent:70,compress_keep_steps:3,compress_model:'',learning_mode:'suggest',learning_min_steps:3,learning_max_lessons:3,auto_resume:true,auto_resume_max_age_minutes:120,native_history:false,contract_retries:2};
   const fixture={calls:[],notices:[notice('job:1','error','Zadanie „Raport” jest błędne i zostało zatrzymane','Błędne wyrażenie cron „zle”.'),notice('job:2','warning','Zadanie „Backup” czeka na Ciebie','Otwórz jego rozmowę.'),notice('jobs_summary','info','Harmonogram po starcie','Aktywne zadania automatyczne: 2.')],corrupt:true};
   window.__fixture=fixture;
   window.__emit=(event,payload)=>(listeners[event]||[]).forEach(cb=>cb({event,id:0,payload}));
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:(event)=>{listeners[event]=[];}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}
    if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations:[],prompts:[],proxy_enabled:true,auto_approve_powershell:false,claude_code:null,active_conversation_id:null,autonomy_error:'x'};
    if(cmd==='list_conversations')return[];if(cmd==='get_messages')return[];if(cmd==='usage_summary')return usage;
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_tasks'||cmd==='runtime_events')return[];
    if(cmd==='notices_list')return JSON.parse(JSON.stringify(fixture.notices));
    if(cmd==='notice_dismiss'){fixture.notices=fixture.notices.filter(n=>n.key!==args.key);return;}
    if(cmd==='autonomy_settings'){if(fixture.corrupt)throw new Error('Uszkodzone ustawienia trybu autonomicznego: niepoprawny JSON (expected ident). Przywróć domyślne w Ustawienia → Tryb autonomiczny.');return defaults;}
    if(cmd==='reset_autonomy_settings'){fixture.corrupt=false;return defaults;}
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto(app.url);
  const stack=page.getByRole('region',{name:'Powiadomienia',exact:true});
  await stack.waitFor();
  assert.equal(await stack.locator('.notice').count(),3);
  // Prawy górny róg okna.
  const box=await stack.boundingBox();
  assert.ok(box.y<=20&&box.x+box.width>=1280-20&&box.x+box.width<=1280,`pozycja: ${JSON.stringify(box)}`);
  assert.equal(await stack.getByRole('alert').count(),1,'tylko błąd ma role=alert');
  assert.ok((await stack.getByRole('alert').innerText()).includes('jest błędne'));
  // Zamknięcie jednej karty.
  await stack.locator('.notice-warning').getByRole('button',{name:'Zamknij powiadomienie',exact:true}).click();
  await page.waitForFunction(()=>document.querySelectorAll('.notice').length===2);
  assert.ok(await page.evaluate(()=>window.__fixture.calls.some(c=>c.cmd==='notice_dismiss'&&c.args.key==='job:2')));
  // Ten sam klucz zastępuje kartę, nowy klucz dodaje.
  await page.evaluate(()=>window.__emit('app_notice',{key:'job:1',level:'error',source:'jobs',title:'Zadanie „Raport” ma błąd',text:'Drugi komunikat',created_at:''}));
  await page.waitForFunction(()=>document.querySelector('.notice-error')?.textContent?.includes('Drugi komunikat'));
  assert.equal(await stack.locator('.notice').count(),2);
  await page.evaluate(()=>window.__emit('app_notice',{key:'job:3',level:'warning',source:'jobs',title:'Nowe ostrzeżenie',text:'',created_at:''}));
  await page.waitForFunction(()=>document.querySelectorAll('.notice').length===3);
  // Zdarzenie zdejmujące kartę (naprawa zadania).
  await page.evaluate(()=>window.__emit('app_notice_dismissed',{key:'job:3'}));
  await page.waitForFunction(()=>document.querySelectorAll('.notice').length===2);
  // Info znika samo po kilkunastu sekundach, błąd zostaje.
  await page.waitForFunction(()=>!document.querySelector('.notice-info'),null,{timeout:16000});
  assert.equal(await stack.locator('.notice-error').count(),1);
  // Zamknij wszystkie.
  await page.evaluate(()=>window.__emit('app_notice',{key:'job:9',level:'warning',source:'jobs',title:'Drugie',text:'',created_at:''}));
  await stack.getByRole('button',{name:'Zamknij wszystkie',exact:true}).click();
  await page.waitForFunction(()=>!document.querySelector('.notice-stack'));
  // Uszkodzone ustawienia autonomii: komunikat i przywracanie.
  await page.getByRole('button',{name:'Ustawienia',exact:true}).click();
  await page.getByRole('navigation',{name:'Sekcje ustawień',exact:true}).getByRole('button',{name:/Tryb autonomiczny/}).click();
  await page.getByText(/Uszkodzone ustawienia trybu autonomicznego/).waitFor();
  assert.equal(await page.getByRole('alert').filter({hasText:'Uszkodzone ustawienia'}).count(),1);
  await page.getByRole('button',{name:'Przywróć ustawienia domyślne',exact:true}).click();
  await page.getByText('Przywrócono domyślne ustawienia trybu autonomicznego.').waitFor();
  assert.ok(await page.evaluate(()=>window.__fixture.calls.some(c=>c.cmd==='reset_autonomy_settings')));
  assert.deepEqual(errors,[]);
  console.log('notices-ui-smoke: OK');
 } finally { await app.close(); }
})().catch(error=>{console.error(error);process.exitCode=1;});

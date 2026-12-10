// Smoke test UI (atrapa backendu): widok Pamięć, biblioteka skilli z podpowiedziami `/nazwa` i edytor zadań harmonogramu z cronem.
// Sprawdza: szkic pamięci widać i zatwierdza się (memory_set_status_cmd), nowy wpis i edycja i usunięcie wołają właściwe komendy;
// wiersz skilla pokazuje /nazwa, opis i liczbę plików towarzyszących, a plik towarzyszący nie ma własnego wiersza; wpisanie `/` podpowiada skill;
// edytor zadania: cykl cron pokazuje pole wyrażenia, błędne wyrażenie ma powód, poprawne najbliższe terminy, a zapis niesie cronExpr/autoRun/folder/dostawcę.
// Uruchomienie (Windows): node .tools\library-ui-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/library-ui-smoke.cjs (wymaga linuksowego node_modules, np. z kopii z `pnpm install`).
const {installDefaults,startApp}=require('./lib/tauri-mock.cjs');
const assert=require('node:assert/strict');
(async()=>{
 const app=await startApp({viewport:{width:1280,height:900}});
 const {page,errors}=app;
 try {
  await installDefaults(page);await page.addInitScript(()=>{
   const now=new Date().toISOString();const callbacks={};let counter=0;
   const settings={proxy_url:'https://example.invalid',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:true,team_mode:false,team_rounds:1,team_concurrency:2,default_working_directory:'/tmp'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const memory=(id,title,status,extra={})=>({id,scope:'global',folder:'',kind:'fact',title,summary:'Opis '+title,content:'Treść '+title,status,source:status==='draft'?'model':'user',created_at:now,updated_at:now,uses:0,...extra});
   const doc=(id,title,kind,extra={})=>({id,title,kind,source_path:'/lib/'+id,enabled:true,chars:100,updated_at:now,always:false,status:'',scope:'',skill_name:'',skill_description:'',no_model:false,no_user:false,skill_dir:'',...extra});
   const fixture={calls:[],
     memory:[memory('M-DRAFT-1','Serwer testowy','draft'),memory('M-ACTIVE-1','Styl odpowiedzi','active',{kind:'feedback'})],
     documents:[doc('S1','Przegląd kodu','skill',{skill_name:'przeglad-kodu',skill_description:'Przegląd kodu krok po kroku, użyj przy code review.',skill_dir:'/lib/przeglad'}),
       doc('R1','Lista kontrolna towarzysząca','reference',{enabled:false,skill_dir:'/lib/przeglad'}),doc('R2','Zwykła referencja','reference')],
     jobs:[]};
   window.__fixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen')return args.handler;if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations:[],prompts:[],proxy_enabled:true,auto_approve_powershell:false,claude_code:null,active_conversation_id:null};
    if(cmd==='list_conversations')return[];
    if(cmd==='get_messages')return[];
    if(cmd==='usage_summary')return usage;
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_tasks'||cmd==='runtime_events')return[];
    if(cmd==='memory_list')return JSON.parse(JSON.stringify(fixture.memory));
    if(cmd==='memory_set_status_cmd'){fixture.memory=fixture.memory.map(e=>e.id===args.id?{...e,status:args.status}:e);return;}
    if(cmd==='memory_save_cmd'){fixture.memory.push(memory('M-NEW-'+fixture.memory.length,args.title,'active',{scope:args.scope,kind:args.kind,content:args.content,summary:args.summary||args.content,folder:args.folder||''}));return{status:'active'};}
    if(cmd==='memory_update_cmd'){fixture.memory=fixture.memory.map(e=>e.id===args.id?{...e,title:args.title,content:args.content,kind:args.kind}:e);return;}
    if(cmd==='memory_delete_cmd'){fixture.memory=fixture.memory.filter(e=>e.id!==args.id);return;}
    if(cmd==='list_documents')return JSON.parse(JSON.stringify(fixture.documents));
    if(cmd==='jobs_list')return fixture.jobs;
    if(cmd==='jobs_cron_preview'){
     if(!/^30 8 \* \* 1-5$/.test(args.expression))throw 'Wartość 61 poza zakresem 0–59 w wyrażeniu cron';
     return[1,2,3].map(n=>new Date(Date.now()+n*86400000).toISOString());
    }
    if(cmd==='save_job'){fixture.jobs.push({id:'J1',title:args.title,prompt:args.prompt,scheduled_at:args.scheduledAt,recurrence:args.recurrence,cron_expr:args.cronExpr||'',auto_run:!!args.autoRun,working_directory:args.workingDirectory||'',provider:args.provider||'',enabled:args.enabled,status:'scheduled',last_run_at:null,last_error:null,conversation_id:null});return;}
    if(cmd==='pick_working_directory')return '/home/x/proj';
    if(['team_runs','mcp_servers','ssh_profiles_list','list_project_memory','mcp_status'].includes(cmd))return[];
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto(app.url);
  const calls=name=>page.evaluate(n=>window.__fixture.calls.filter(c=>c.cmd===n).map(c=>c.args),name);
  const nav=text=>page.locator('.nav-item').filter({hasText:text});

  // 1. Podpowiedzi poleceń skilli nad polem wiadomości.
  const composer=page.getByLabel('Wiadomość do modelu');
  await composer.waitFor();
  await composer.fill('/prz');
  const suggestion=page.locator('.skill-suggestions button').first();
  await suggestion.waitFor();
  assert.match(await suggestion.innerText(),/\/przeglad-kodu/);
  await suggestion.click();
  assert.equal(await composer.inputValue(),'/przeglad-kodu ');
  await composer.fill('zwykła wiadomość');
  assert.equal(await page.locator('.skill-suggestions').count(),0,'bez ukośnika brak podpowiedzi');

  // 2. Biblioteka: skill z opisem, poleceniem i licznikiem plików; plik towarzyszący bez własnego wiersza.
  await nav('Skille i referencje').click();
  const row=page.locator('.document-row').filter({hasText:'Przegląd kodu'});
  await row.waitFor();
  const rowText=await row.innerText();
  assert.match(rowText,/\/przeglad-kodu/);assert.match(rowText,/Przegląd kodu krok po kroku/);assert.match(rowText,/Pliki towarzyszące: 1/);
  assert.equal(await page.locator('.document-row').count(),2,'skill + zwykła referencja; plik towarzyszący ukryty');
  assert.equal(await page.locator('.document-row').filter({hasText:'Lista kontrolna towarzysząca'}).count(),0);

  // 3. Edytor zadania z cronem.
  await nav('Harmonogram').click();
  await page.getByRole('button',{name:'Nowe zadanie'}).first().click();
  await page.getByLabel(/Nazwa zadania/).fill('Raport poranny');
  await page.getByLabel('Prompt',{exact:true}).fill('Zbierz raport');
  assert.equal(await page.getByLabel(/Wyrażenie cron/).count(),0,'pole cron tylko dla cyklu cron');
  await page.getByLabel('Powtarzanie').selectOption('cron');
  const cron=page.getByLabel(/Wyrażenie cron/);
  await cron.fill('61 * * * *');
  await page.getByText(/poza zakresem 0–59/).waitFor();
  await cron.fill('30 8 * * 1-5');
  await page.getByText(/Najbliższe terminy:/).waitFor();
  assert.equal(await page.getByLabel(/Termin lokalny/).count(),0,'termin lokalny niepotrzebny przy cronie');
  await page.getByLabel('Uruchamiaj automatycznie').check();
  await page.getByRole('button',{name:'Wybierz folder'}).click();
  await page.waitForFunction(()=>[...document.querySelectorAll('input')].some(i=>i.value==='/home/x/proj'));
  await page.locator('select').filter({has:page.locator('option[value="openai"]')}).selectOption('openai');
  await page.getByRole('button',{name:'Zapisz zadanie'}).click();
  await page.waitForFunction(()=>window.__fixture.calls.some(c=>c.cmd==='save_job'));
  const saved=(await calls('save_job'))[0];
  assert.equal(saved.recurrence,'cron');assert.equal(saved.cronExpr,'30 8 * * 1-5');assert.equal(saved.autoRun,true);
  assert.equal(saved.workingDirectory,'/home/x/proj');assert.equal(saved.provider,'openai');
  await page.getByText('Raport poranny').first().waitFor();
  assert.match(await page.locator('.job-card').first().innerText(),/Cron: 30 8 \* \* 1-5/);
  assert.match(await page.locator('.job-card').first().innerText(),/Automat/);

  // 4. Pamięć: szkic z kropką w panelu, zatwierdzenie, nowy wpis, edycja, usunięcie.
  assert.equal(await nav('Pamięć').locator('.jobs-nav-dot').count(),1,'kropka przy Pamięć, gdy jest szkic');
  await nav('Pamięć').click();
  await page.getByRole('heading',{name:'Szkice do zatwierdzenia (1)'}).waitFor();
  await page.getByRole('button',{name:'Zatwierdź'}).click();
  await page.waitForFunction(()=>window.__fixture.calls.some(c=>c.cmd==='memory_set_status_cmd'));
  assert.deepEqual((await calls('memory_set_status_cmd'))[0],{id:'M-DRAFT-1',status:'active'});
  await page.getByRole('heading',{name:/Szkice do zatwierdzenia/}).waitFor({state:'detached'});
  await page.getByText('Serwer testowy').first().waitFor();
  await page.getByRole('button',{name:'Nowy wpis'}).click();
  await page.getByLabel('Tytuł',{exact:true}).fill('Wersja Node');
  await page.getByRole('dialog').locator('textarea').fill('Projekt używa Node 24.');
  await page.getByRole('dialog').locator('select').filter({has:page.locator('option[value="reference"]')}).selectOption('reference');
  await page.getByRole('button',{name:'Zapisz',exact:true}).click();
  await page.waitForFunction(()=>window.__fixture.calls.some(c=>c.cmd==='memory_save_cmd'));
  const created=(await calls('memory_save_cmd'))[0];
  assert.equal(created.scope,'global');assert.equal(created.kind,'reference');assert.equal(created.title,'Wersja Node');assert.equal(created.folder,null);
  await page.getByText('Wersja Node').first().waitFor();
  await page.getByRole('button',{name:'Edytuj wpis Styl odpowiedzi'}).click();
  assert.equal(await page.getByLabel('Tytuł',{exact:true}).inputValue(),'Styl odpowiedzi');
  await page.getByLabel('Tytuł',{exact:true}).fill('Styl rozmowy');
  await page.getByRole('button',{name:'Zapisz',exact:true}).click();
  await page.waitForFunction(()=>window.__fixture.calls.some(c=>c.cmd==='memory_update_cmd'));
  assert.equal((await calls('memory_update_cmd'))[0].title,'Styl rozmowy');
  await page.getByRole('button',{name:'Usuń wpis Styl rozmowy'}).click();
  await page.getByRole('dialog').getByRole('button',{name:'Usuń',exact:true}).click();
  await page.waitForFunction(()=>window.__fixture.calls.some(c=>c.cmd==='memory_delete_cmd'));
  assert.equal((await calls('memory_delete_cmd'))[0].id,'M-ACTIVE-1');
  await page.getByText('Styl rozmowy').first().waitFor({state:'detached'});
  // Filtr zakresu i wyszukiwanie.
  await page.getByRole('tab',{name:'Projekt'}).click();
  await page.getByText('Brak wpisów pasujących do filtra.').waitFor();
  assert.deepEqual(errors,[]);
  console.log('library-ui-smoke: OK');
 } finally { await app.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

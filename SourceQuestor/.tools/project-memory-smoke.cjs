// Smoke test UI (22.11.2026): okno „Pamięć projektu” przy wyborze folderu (pływające, jak „Zadania AI”) pokazuje wpisy pamięci tego projektu i ogólne,
// ukrywa wpisy innych projektów, zatwierdza szkice, filtruje zakładkami, a „Nowy wpis” ma domyślnie zakres projektu z folderem rozmowy.
// Aliasów SSH już tam nie ma. Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/project-memory-smoke.cjs (z kopii z linuksowym node_modules).
const {installDefaults,startApp}=require('./lib/tauri-mock.cjs');
const assert=require('node:assert/strict');
(async()=>{
 const app=await startApp({viewport:{width:1280,height:900}});
 const {page,errors}=app;
 try {
  await installDefaults(page);await page.addInitScript(()=>{
   const now=new Date().toISOString();const callbacks={},listeners={};let counter=0;
   const settings={proxy_url:'https://example.invalid',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:true,default_working_directory:'/tmp/projA'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const conversation={id:'A',title:'Praca w projekcie A',updated_at:now,pinned:false,archived:false,working_directory:'/tmp/projA',mode:'local',provider:'claude'};
   const entry=(id,title,scope,folder,status,extra={})=>({id,scope,folder,kind:'fact',title,summary:'Opis '+title,content:'Treść '+title,status,source:status==='draft'?'model':'user',created_at:now,updated_at:now,uses:0,...extra});
   const fixture={calls:[],memory:[entry('G1','Styl odpowiedzi','global','','active',{kind:'feedback'}),entry('PA1','Serwer testowy A','project','/tmp/projA','active'),entry('PB1','Serwer testowy B','project','/tmp/projB','active'),
     entry('DA1','Szkic dla A','project','/tmp/projA','draft'),entry('DB1','Szkic dla B','project','/tmp/projB','draft')]};
   window.__fixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:(event)=>{listeners[event]=[];}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}
    if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations:[conversation],prompts:[],proxy_enabled:true,auto_approve_powershell:false,claude_code:null,active_conversation_id:'A'};
    if(cmd==='list_conversations')return args.archived?[]:[conversation];
    if(cmd==='get_messages')return[{id:'M1',conversation_id:'A',role:'user',content:'Praca',status:'success',created_at:now}];
    if(cmd==='usage_summary')return usage;
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_tasks'||cmd==='runtime_events')return[];
    if(cmd==='memory_list')return JSON.parse(JSON.stringify(fixture.memory));
    if(cmd==='memory_set_status_cmd'){fixture.memory=fixture.memory.map(e=>e.id===args.id?{...e,status:args.status}:e);return;}
    if(cmd==='memory_save_cmd'){fixture.memory.push(entry('N'+fixture.memory.length,args.title,args.scope,args.folder||'','active'));return{status:'active'};}
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto(app.url);
  await page.getByText('Praca w projekcie A',{exact:true}).first().click();
  await page.getByRole('button',{name:'Pamięć projektu',exact:true}).click();
  const win=page.getByRole('region',{name:'Pamięć projektu',exact:true});
  await win.waitFor();
  // Wpisy tego projektu i ogólne tak, innych projektów nie; szkic tylko dla tego projektu.
  await win.getByText('Serwer testowy A',{exact:true}).waitFor();
  await win.getByText('Styl odpowiedzi',{exact:true}).waitFor();
  assert.equal(await win.getByText('Serwer testowy B',{exact:true}).count(),0);
  await win.getByText('Szkic dla A',{exact:true}).waitFor();
  assert.equal(await win.getByText('Szkic dla B',{exact:true}).count(),0);
  assert.equal(await page.getByText(/alias SSH/i).count(),0,'aliasów SSH już nie ma');
  // Zatwierdzenie szkicu z okna.
  await win.getByRole('button',{name:'Zatwierdź'}).click();
  await page.waitForFunction(()=>window.__fixture.calls.some(c=>c.cmd==='memory_set_status_cmd'&&c.args.id==='DA1'&&c.args.status==='active'));
  // Zakładki: tylko ten projekt / ogólne.
  await win.getByRole('tab',{name:'Tylko ten projekt',exact:true}).click();
  assert.equal(await win.getByText('Styl odpowiedzi',{exact:true}).count(),0);
  await win.getByText('Serwer testowy A',{exact:true}).waitFor();
  await win.getByRole('tab',{name:'Ogólne',exact:true}).click();
  await win.getByText('Styl odpowiedzi',{exact:true}).waitFor();
  assert.equal(await win.getByText('Serwer testowy A',{exact:true}).count(),0);
  // Nowy wpis: domyślnie zakres projektu z folderem rozmowy.
  await win.getByRole('button',{name:'Nowy wpis'}).click();
  const editor=page.getByRole('dialog',{name:'Nowy wpis'});
  await editor.waitFor();
  assert.equal(await editor.getByLabel('Zakres').inputValue(),'project');
  assert.equal(await editor.getByRole('textbox').first().inputValue(),'/tmp/projA');
  await editor.getByLabel('Tytuł').fill('Nowa notatka');
  await editor.getByLabel('Treść').fill('Treść notatki');
  await editor.getByRole('button',{name:'Zapisz'}).click();
  await page.waitForFunction(()=>window.__fixture.calls.some(c=>c.cmd==='memory_save_cmd'&&c.args.scope==='project'&&c.args.folder==='/tmp/projA'&&c.args.title==='Nowa notatka'));
  // Escape zamyka okno.
  await win.press('Escape');
  await win.waitFor({state:'hidden'});
  assert.deepEqual(errors,[]);
  console.log('project-memory-smoke: OK');
 } finally { await app.close(); }
})().catch(error=>{console.error(error);process.exitCode=1;});

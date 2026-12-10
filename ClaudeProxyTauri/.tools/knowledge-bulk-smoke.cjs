// Smoke test UI (15.11.2026): biblioteka skilli i referencji — „Zaznacz wszystkie”, „Usuń wszystkie” i Enter/Escape w oknach potwierdzenia.
// Uruchomienie (Windows): node .tools\knowledge-bulk-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/knowledge-bulk-smoke.cjs (z kopii w .linux-build).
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
   const now=new Date().toISOString();let counter=0;
   const settings={proxy_url:'',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:false,team_mode:false,team_rounds:1,team_concurrency:2,default_working_directory:'/tmp'};
   let documents=[
    {id:'b',title:'Polecenia aplikacji',kind:'reference',source_path:'wbudowane://app-api',enabled:true,builtin:true,always:false,chars:100,updated_at:now},
    {id:'d1',title:'Procedura kopii',kind:'reference',source_path:'/tmp/kopie.md',enabled:false,always:false,chars:1200,updated_at:now},
    {id:'d2',title:'Zasady pracy',kind:'skill',source_path:'/tmp/SKILL.md',enabled:true,always:false,chars:800,updated_at:now},
    {id:'d3',title:'Daily review',kind:'skill',source_path:'/tmp/daily/SKILL.md',enabled:false,always:false,chars:500,updated_at:now}];
   const fixture={calls:[]};window.__kbFixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:()=>++counter,unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen')return args.handler;if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'F',conversations:[{id:'C1',title:'Do usunięcia',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'chat',provider:'openai'}],prompts:[],proxy_enabled:false,auto_approve_powershell:false,claude_code:null,active_conversation_id:null,openai:{token_present:true,model:'g'},openrouter:{token_present:false,model:''},proxy_alternative:'openai'};
    if(cmd==='list_conversations')return args.archived||window.__kbFixture.calls.some(c=>c.cmd==='delete_conversation')?[]:[{id:'C1',title:'Do usunięcia',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'chat',provider:'openai'}];
    if(cmd==='list_documents')return documents.map(d=>({...d}));
    if(cmd==='toggle_document'){documents.find(d=>d.id===args.id).enabled=args.enabled;return;}
    if(cmd==='delete_document'){documents=documents.filter(d=>d.id!==args.id);return;}
    if(cmd==='usage_summary')return{requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
    if(['runtime_tasks','runtime_events','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory','mcp_status','get_messages'].includes(cmd))return[];
    return window.__defaultInvoke(cmd,args);}};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  await page.getByRole('button',{name:/Skille i referencje/}).first().click();
  // Wersja kompilacji w stopce panelu bocznego: DDMMRRRR-GGMM.
  assert.match(await page.locator('.workspace-footer .app-build').innerText(),/^v \d{8}-\d{4}$/);
  const all=page.getByRole('checkbox',{name:'Zaznacz wszystkie'});
  await all.waitFor();
  assert.equal(await all.isChecked(),false);
  // Zaznacz wszystkie: włącza tylko wyłączone, pomija wbudowane.
  await all.check();
  await page.waitForFunction(()=>document.querySelectorAll('.document-row.enabled').length===4);
  const toggles=()=>page.evaluate(()=>window.__kbFixture.calls.filter(c=>c.cmd==='toggle_document').map(c=>c.args.id+':'+c.args.enabled));
  assert.deepEqual((await toggles()).sort(),['d1:true','d3:true']);
  await page.waitForFunction(()=>document.querySelector('input[aria-label="Zaznacz wszystkie"]').checked);
  // Odznacz wszystkie.
  await all.uncheck();
  await page.waitForFunction(()=>document.querySelectorAll('.document-row.enabled').length===1);
  // Pojedyncze usuwanie: Escape anuluje.
  await page.getByRole('button',{name:'Usuń Zasady pracy'}).click();
  await page.getByRole('dialog',{name:'Usuń materiał'}).waitFor();
  await page.keyboard.press('Escape');
  await page.getByRole('dialog',{name:'Usuń materiał'}).waitFor({state:'detached'});
  // Wyszukiwanie zawęża operacje zbiorcze: „Usuń widoczne (1)”, Enter potwierdza.
  await page.getByRole('textbox',{name:'Szukaj skilla lub referencji'}).fill('daily');
  await page.getByRole('button',{name:'Usuń widoczne (1)'}).click();
  await page.getByRole('dialog',{name:'Usuń materiały'}).waitFor();
  await page.keyboard.press('Enter');
  await page.getByRole('dialog',{name:'Usuń materiały'}).waitFor({state:'detached'});
  await page.getByRole('textbox',{name:'Szukaj skilla lub referencji'}).fill('');
  // Usuń wszystkie: Enter potwierdza, wbudowany zostaje.
  await page.getByRole('button',{name:'Usuń wszystkie (2)'}).click();
  await page.getByRole('dialog',{name:'Usuń materiały'}).waitFor();
  await page.keyboard.press('Enter');
  await page.waitForFunction(()=>document.querySelectorAll('.document-row').length===1);
  const deleted=await page.evaluate(()=>window.__kbFixture.calls.filter(c=>c.cmd==='delete_document').map(c=>c.args.id));
  assert.deepEqual(deleted,['d3','d1','d2']);
  assert.ok(await page.getByRole('button',{name:'Usuń wszystkie (0)'}).isDisabled());
  // Okno „Usunąć rozmowę?” (wspólny Modal): Escape anuluje, Enter potwierdza.
  const row=page.locator('.conversation-row').first();await row.hover();
  await page.getByRole('button',{name:'Opcje rozmowy Do usunięcia'}).click();
  await page.locator('.context-menu').getByRole('button',{name:'Usuń rozmowę'}).click();
  await page.getByRole('dialog',{name:'Usunąć rozmowę?'}).waitFor();
  await page.keyboard.press('Escape');
  await page.getByRole('dialog',{name:'Usunąć rozmowę?'}).waitFor({state:'detached'});
  await row.hover();
  await page.getByRole('button',{name:'Opcje rozmowy Do usunięcia'}).click();
  await page.locator('.context-menu').getByRole('button',{name:'Usuń rozmowę'}).click();
  await page.getByRole('dialog',{name:'Usunąć rozmowę?'}).waitFor();
  await page.keyboard.press('Enter');
  await page.waitForFunction(()=>window.__kbFixture.calls.filter(c=>c.cmd==='delete_conversation').length===1);
  assert.deepEqual(errors,[]);
  console.log('knowledge-bulk-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

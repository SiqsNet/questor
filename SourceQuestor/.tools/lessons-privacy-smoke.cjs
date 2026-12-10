// Smoke test UI (15.11.2026): wnioski z debaty w bibliotece (status, folder, potwierdzanie) i przełącznik pseudonimów w Ustawienia → Sesje SSH.
// Uruchomienie (Windows): node .tools\lessons-privacy-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/lessons-privacy-smoke.cjs (z kopii w .linux-build).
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
   const now=new Date().toISOString();let counter=0;let privacy=true;
   const settings={proxy_url:'',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:false,team_mode:false,team_rounds:1,team_concurrency:2,default_working_directory:'/tmp'};
   const documents=[{id:'L1',title:'Reload nginx po zmianie certyfikatu',kind:'reference',source_path:'debata://D1/1',enabled:true,always:false,chars:120,updated_at:now,status:'unconfirmed',scope:'/srv/app'},
    {id:'d2',title:'Zasady pracy',kind:'skill',source_path:'/tmp/SKILL.md',enabled:true,always:false,chars:800,updated_at:now,status:'',scope:''}];
   const fixture={calls:[]};window.__lpFixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:()=>++counter,unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen')return args.handler;if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'F',conversations:[],folders:[],prompts:[],proxy_enabled:false,auto_approve_powershell:false,claude_code:null,active_conversation_id:null,openai:{token_present:true,model:'g'},openrouter:{token_present:false,model:''},proxy_alternative:'openai'};
    if(cmd==='list_documents')return documents.map(d=>({...d}));
    if(cmd==='lesson_set_status'){documents.find(d=>d.id===args.id).status=args.status;return;}
    if(cmd==='privacy_pseudonyms')return privacy;
    if(cmd==='set_privacy_pseudonyms'){privacy=args.enabled;return;}
    if(cmd==='usage_summary')return{requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
    if(['list_conversations','runtime_tasks','runtime_events','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory','mcp_status','get_messages'].includes(cmd))return[];
    if(cmd==='ssh_keys_list')return{keys:[]};
    return window.__defaultInvoke(cmd,args);}};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  // Biblioteka: wniosek ma status i folder; potwierdzenie wywołuje lesson_set_status.
  await page.getByRole('button',{name:/Skille i referencje/}).first().click();
  const row=page.locator('.document-row').filter({hasText:'Reload nginx'});
  await row.waitFor();
  const text=await row.innerText();
  assert.ok(text.includes('Wniosek z debaty')&&text.includes('folder: /srv/app')&&text.includes('niepotwierdzony'),text);
  assert.equal(await page.locator('.document-row').filter({hasText:'Zasady pracy'}).locator('.lesson-status').count(),0);
  await row.getByRole('button',{name:'Potwierdź wniosek Reload nginx po zmianie certyfikatu'}).click();
  await page.waitForFunction(()=>window.__lpFixture.calls.some(c=>c.cmd==='lesson_set_status'&&c.args.id==='L1'&&c.args.status==='confirmed'));
  await row.locator('.lesson-status.confirmed').waitFor();
  // Ustawienia → Sesje SSH: przełącznik pseudonimów.
  await page.getByRole('button',{name:'Ustawienia',exact:true}).click();
  await page.getByRole('navigation',{name:'Sekcje ustawień'}).getByRole('button',{name:/^Sesje SSH/}).click();
  const toggle=page.getByRole('checkbox',{name:'Zastępuj adresy IP, hosty i loginy pseudonimami'});
  await toggle.waitFor();
  assert.equal(await toggle.isChecked(),true);
  await toggle.uncheck();
  await page.waitForFunction(()=>window.__lpFixture.calls.some(c=>c.cmd==='set_privacy_pseudonyms'&&c.args.enabled===false));
  assert.deepEqual(errors,[]);
  console.log('lessons-privacy-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

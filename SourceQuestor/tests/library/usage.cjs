// Smoke test UI: okno „Materiały” (knowledge_usage.tsx) i „zawsze dołączaj” w bibliotece (13.11.2026).
// Sprawdza: przycisk „Materiały” w górnym pasku otwiera okno; lista tur z użytymi materiałami (ścieżka, liczba), szczegóły
// (trafienia, „zawsze”, znaki), podgląd treści materiału (get_document); stan pusty w rozmowie bez użyć;
// w bibliotece pinezka „Zawsze dołączaj” wywołuje set_document_always.
// Uruchomienie (Windows): node .tools\knowledge-usage-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/knowledge-usage-smoke.cjs (z kopii w .linux-build).
const {chromium}=require('../../node_modules/playwright-core');
const {installDefaults}=require('../../.tools/lib/tauri-mock.cjs');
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
   const conversations=[{id:'A',title:'Z materiałami',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'chat',provider:'openai'},{id:'B',title:'Bez materiałów',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'chat',provider:'openai'}];
   const documents=[{id:'d1',title:'Procedura kopii',kind:'reference',source_path:'/tmp/kopie.md',enabled:true,always:false,chars:1200,updated_at:now},{id:'d2',title:'Zasady pracy',kind:'skill',source_path:'/tmp/SKILL.md',enabled:true,always:true,chars:800,updated_at:now}];
   const usage={A:[{id:'u1',path:'openai_agent',query:'Jak przywrócić bazę z kopii?',chars:2100,truncated:false,created_at:now,sources:[{id:'d2',title:'Zasady pracy',kind:'skill',chars:800,score:0,always:true,cut:false},{id:'d1',title:'Procedura kopii',kind:'reference',chars:1200,score:7,always:false,cut:false,fragment:'HISTORICAL_ONLY',revision:'old-revision',delivery:'full',provider:'openai',offset:0,next_offset:null}]}],B:[]};
   const fixture={calls:[]};window.__kuFixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:()=>++counter,unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen')return args.handler;if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'F',conversations,prompts:[],proxy_enabled:false,auto_approve_powershell:false,claude_code:null,active_conversation_id:null,openai:{token_present:true,model:'g'},openrouter:{token_present:false,model:''},proxy_alternative:'openai'};
    if(cmd==='list_conversations')return args.archived?[]:conversations;
    if(cmd==='get_messages')return[];
    if(cmd==='list_documents')return documents.map(d=>({...d}));
    if(cmd==='get_document')return{...documents.find(d=>d.id===args.id),content:'TREŚĆ_MATERIAŁU pgbackrest restore'};
    if(cmd==='knowledge_usage')return usage[args.conversationId]??[];
    if(cmd==='set_document_always'){documents.find(d=>d.id===args.id).always=args.always;return;}
    if(cmd==='usage_summary')return{requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
    if(cmd==='context_policy')return{context_tokens:262144,output_reserve:4096,system_reserve:2048};
    if(['runtime_tasks','runtime_events','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory','mcp_status'].includes(cmd))return[];
    return window.__defaultInvoke(cmd,args);}};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  await page.getByRole('button',{name:/Z materiałami/}).first().click();
  await page.getByRole('button',{name:'Materiały'}).click();
  const panel=page.getByRole('region',{name:'Użyte materiały'}).or(page.locator('[aria-label="Użyte materiały"]'));
  await panel.first().waitFor();
  // Okno przesuwa się za nagłówek tak jak „Zadania AI”.
  const box=async()=>panel.first().boundingBox();
  const before=await box();
  const head=panel.first().locator('.task-runtime-heading');const hb=await head.boundingBox();
  await page.mouse.move(hb.x+40,hb.y+hb.height/2);await page.mouse.down();await page.mouse.move(hb.x-260,hb.y+hb.height/2+120,{steps:8});await page.mouse.up();
  const after=await box();
  assert.ok(Math.abs(after.x-(before.x-300))<3&&Math.abs(after.y-(before.y+120))<3,'przesunięcie okna: '+JSON.stringify({before,after}));
  const text=await panel.first().innerText();
  for(const needle of ['OpenAI · agent','2 materiały','Procedura kopii','trafień: 7','zawsze','Zasady pracy','W bibliotece: 2']) assert.ok(text.includes(needle),needle+': '+text);
  await panel.first().getByRole('button',{name:'Podgląd Procedura kopii'}).click();
  await page.getByRole('dialog',{name:'Podgląd Procedura kopii'}).getByText(/HISTORICAL_ONLY/).waitFor();
  assert.equal(await page.evaluate(()=>window.__kuFixture.calls.filter(c=>c.cmd==='get_document').length),0,'historical delivery must not fetch current document');
  await page.keyboard.press('Escape');
  await page.getByRole('dialog',{name:'Podgląd Procedura kopii'}).waitFor({state:'detached'});
  // Rozmowa bez użyć: stan pusty.
  await page.getByRole('button',{name:/Bez materiałów/}).first().click();
  await page.getByText('W tej rozmowie nie użyto jeszcze żadnych materiałów.').waitFor();
  // Biblioteka: pinezka „Zawsze dołączaj”.
  await page.getByRole('button',{name:'Otwórz bibliotekę'}).click();
  await page.getByRole('button',{name:'Przypnij do indeksu: Procedura kopii'}).click();
  await page.waitForFunction(()=>window.__kuFixture.calls.some(c=>c.cmd==='set_document_always'&&c.args.id==='d1'&&c.args.always===true));
  assert.deepEqual(errors,[]);
  console.log('knowledge-usage-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

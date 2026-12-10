// Smoke test UI: adres AI Proxy jest opcjonalny (od 13.11.2026).
// Sprawdza: bez adresu wskaźnik „AI Proxy nieskonfigurowany” i brak prób healthcheck; przyciski testów nieaktywne;
// pole adresu nie jest wymagane — wyczyszczenie i zapis wysyła pusty adres do backendu.
// Uruchomienie (Windows): node .tools\proxy-optional-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/proxy-optional-smoke.cjs (wymaga linuksowego node_modules, np. z .linux-build).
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
  const run=async(initialUrl)=>{
   const page=await browser.newPage({viewport:{width:1440,height:1100}});const errors=[];page.on('pageerror',error=>errors.push(error.message));
   await installDefaults(page);await page.addInitScript(url=>{
    const now=new Date().toISOString();const callbacks={};let counter=0;
    const settings={proxy_url:url,theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:false,team_mode:false,team_rounds:1,team_concurrency:2,default_working_directory:'/tmp'};
    const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
    const provider={token_present:false,model:''};
    const fixture={calls:[]};window.__proxyFixture=fixture;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
    window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
     fixture.calls.push({cmd,args});
     if(cmd==='plugin:event|listen')return args.handler;if(cmd==='plugin:event|unlisten')return;
     if(cmd==='bootstrap')return{settings:{...settings},db_path:'FIXTURE.sqlite3',conversations:[],prompts:[],proxy_enabled:true,auto_approve_powershell:false,claude_code:null,active_conversation_id:null,openrouter:provider,openai:provider};
     if(cmd==='save_settings'){settings.proxy_url=args.proxyUrl;return;}
     if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
     if(cmd==='usage_summary')return usage;
     if(cmd==='list_conversations')return[];
     if(cmd==='runtime_tasks'||cmd==='runtime_events')return[];
     if(['list_documents','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory'].includes(cmd))return[];
     return window.__defaultInvoke(cmd,args);
    }};
   },initialUrl);
   await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
   return {page,errors,calls:()=>page.evaluate(()=>window.__proxyFixture.calls)};
  };
  // 1. Brak adresu: neutralny wskaźnik, zero healthcheck, przyciski testów nieaktywne.
  {
   const {page,errors,calls}=await run('');
   await page.getByText('AI Proxy nieskonfigurowany').waitFor();
   await page.waitForTimeout(800);
   assert.equal((await calls()).filter(c=>c.cmd==='healthcheck').length,0,'bez adresu nie sprawdzamy połączenia');
   await page.getByRole('button',{name:'Ustawienia',exact:true}).click();
   const ai=page.getByRole('region',{name:'Konfiguracja AI',exact:true});await ai.waitFor();
   const field=ai.getByRole('textbox',{name:/Adres API \(opcjonalnie\)/});
   assert.equal(await field.getAttribute('required'),null,'pole adresu nie jest wymagane');
   assert.equal(await ai.getByRole('button',{name:/Test odpowiedzi AI Proxy/}).isDisabled(),true);
   assert.deepEqual(errors,[]);
   await page.close();
  }
  // 2. Adres zapisany: wyczyszczenie pola i zapis wysyła pusty adres; potem wskaźnik „nieskonfigurowany”.
  {
   const {page,errors,calls}=await run('https://proxy.example.net');
   await page.getByText(/Proxy online|Sprawdź proxy|Sprawdzanie/).first().waitFor();
   await page.getByRole('button',{name:'Ustawienia',exact:true}).click();
   const ai=page.getByRole('region',{name:'Konfiguracja AI',exact:true});await ai.waitFor();
   await ai.getByRole('textbox',{name:/Adres API \(opcjonalnie\)/}).fill('');
   await ai.getByRole('button',{name:'Zapisz AI Proxy'}).click();
   await page.waitForFunction(()=>window.__proxyFixture.calls.some(c=>c.cmd==='save_settings'&&c.args.proxyUrl===''));
   await page.getByText('AI Proxy nieskonfigurowany').waitFor();
   assert.ok((await calls()).some(c=>c.cmd==='save_settings'&&c.args.proxyUrl===''));
   assert.deepEqual(errors,[]);
   await page.close();
  }
  console.log('proxy-optional-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

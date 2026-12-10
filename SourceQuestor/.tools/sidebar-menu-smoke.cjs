// Smoke test UI: menu opcji zapisanego promptu i rozmowy w panelu bocznym nie jest obcinane przez przewijane listy.
// Odtwarza zgłoszenie z 13.11.2026: przy kilku promptach menu ostatniego promptu wystawało poza listę i nie dało się kliknąć „Usuń”.
// Sprawdza: menu mieści się w oknie i jest widoczne nad innymi elementami, „Usuń” otwiera potwierdzenie i woła delete_prompt;
// to samo dla ostatniej rozmowy (menu otwiera się nad przyciskiem, gdy brakuje miejsca pod nim); przewinięcie listy zamyka menu.
// Uruchomienie (Windows): node .tools\sidebar-menu-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/sidebar-menu-smoke.cjs (wymaga linuksowego node_modules, np. z .linux-build).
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
  const page=await browser.newPage({viewport:{width:1280,height:640}});const errors=[];page.on('pageerror',error=>errors.push(error.message));
  await installDefaults(page);await page.addInitScript(()=>{
   const now=new Date().toISOString();const callbacks={};let counter=0;
   const settings={proxy_url:'https://example.invalid',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:true,team_mode:false,team_rounds:1,team_concurrency:2,default_working_directory:'/tmp'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const fixture={calls:[],prompts:Array.from({length:6},(_,i)=>({id:'P'+i,title:'Prompt numer '+i,content:'Treść '+i,updated_at:now})),
     conversations:Array.from({length:25},(_,i)=>({id:'C'+i,title:'Rozmowa '+i,updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'chat',provider:'claude'}))};
   window.__menuFixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen')return args.handler;if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations:fixture.conversations,prompts:fixture.prompts,proxy_enabled:true,auto_approve_powershell:false,claude_code:null,active_conversation_id:null};
    if(cmd==='delete_prompt'){fixture.prompts=fixture.prompts.filter(p=>p.id!==args.id);return;}
    if(cmd==='list_conversations')return args.archived?[]:fixture.conversations;
    if(cmd==='get_messages')return[];
    if(cmd==='usage_summary')return usage;
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_tasks'||cmd==='runtime_events')return[];
    if(['list_documents','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory','mcp_status'].includes(cmd))return[];
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  const inViewport=async locator=>{const box=await locator.boundingBox();const vp=page.viewportSize();
    return !!box&&box.y>=0&&box.x>=0&&box.y+box.height<=vp.height&&box.x+box.width<=vp.width;};
  // Element na środku pozycji „Usuń” musi być tym przyciskiem (nie zasłonięty, nie obcięty przez kontener listy).
  const reachable=locator=>locator.evaluate(el=>{const r=el.getBoundingClientRect();return document.elementFromPoint(r.left+r.width/2,r.top+r.height/2)?.closest('button')===el;});
  // 1. Ostatni zapisany prompt: menu w oknie, „Usuń” klikalne, potwierdzenie wywołuje delete_prompt.
  const lastPrompt=page.locator('.prompt-row').last();
  await lastPrompt.scrollIntoViewIfNeeded();
  await lastPrompt.hover();
  await page.getByRole('button',{name:'Opcje promptu Prompt numer 5'}).click();
  const menu=page.locator('.context-menu').first();
  const remove=menu.getByRole('button',{name:'Usuń',exact:true});
  assert.ok(await inViewport(menu),'menu promptu mieści się w oknie');
  assert.ok(await reachable(remove),'„Usuń” nie jest obcięte ani zasłonięte');
  await remove.click();
  await page.getByRole('button',{name:'Usuń prompt'}).click();
  await page.waitForFunction(()=>window.__menuFixture.calls.some(c=>c.cmd==='delete_prompt'&&c.args.id==='P5'));
  // 2. Ostatnia rozmowa na dole przewiniętej listy: menu (4 pozycje) otwiera się w oknie, „Usuń rozmowę” klikalne.
  const lastConversation=page.locator('.conversation-row').last();
  await lastConversation.scrollIntoViewIfNeeded();
  await lastConversation.hover();
  await page.getByRole('button',{name:'Opcje rozmowy Rozmowa 24'}).click();
  const conversationMenu=page.locator('.context-menu').first();
  assert.ok(await inViewport(conversationMenu),'menu rozmowy mieści się w oknie');
  assert.ok(await reachable(conversationMenu.getByRole('button',{name:'Usuń rozmowę'})),'„Usuń rozmowę” klikalne');
  // 3. Przewinięcie listy zamyka menu (nie wisi oderwane od przycisku).
  await page.locator('.conversation-row').first().evaluate(el=>{let p=el.parentElement;while(p&&getComputedStyle(p).overflowY==='visible')p=p.parentElement;p?.dispatchEvent(new Event('scroll'));});
  await page.locator('.context-menu').waitFor({state:'detached'});
  assert.deepEqual(errors,[]);
  console.log('sidebar-menu-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

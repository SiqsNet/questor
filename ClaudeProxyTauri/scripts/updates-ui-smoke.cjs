// Regresja aktualizatora na atrapach IPC; brak prawdziwych aktualizacji, modeli i SSH.
const path = require('node:path');
const fs = require('node:fs');
const assert = require('node:assert/strict');
const { pathToFileURL } = require('node:url');
const root = path.resolve(__dirname, '..');
const outputRoot = process.env.CPT_TEST_OUTPUT || fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'quaestor-updates-ui-'));
fs.mkdirSync(outputRoot,{recursive:true});
const { chromium } = require(root + '/node_modules/playwright-core');
const { installDefaults } = require(root + '/.tools/lib/tauri-mock.cjs');
async function fixture(page) {
  await installDefaults(page);
  await page.addInitScript(() => {
    const callbacks = {}, listeners = {}; let n = 0;
    const now = '2026-11-27T09:00:00Z';
    const settings = { proxy_url: 'https://proxy.example', theme: 'dark', color_theme:'default', language:'pl', shell:'auto', timeout_seconds:60, retention_days:30, token_present:false, team_mode:false, team_rounds:1, team_concurrency:2, default_working_directory:'C:/demo' };
    const chat = { id:'DEMO', title:'Przegląd skryptu i środowiska', updated_at:now, pinned:true, archived:false, working_directory:'C:/demo', mode:'local', provider:'openai' };
    const usage = { requests:8, reported_requests:8, unknown_requests:0, input_tokens:12800, output_tokens:1900, cache_read_tokens:9600, cache_creation_tokens:0, total_tokens:14700, cost_usd:0.018, reported_cost_requests:8 };
    const f = window.__uiFixture = { calls:[], decorated:false, maximized:true, failDecorations:false, failZoom:false, sessions:{} };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener(){} };
    const emit = name => { for (const callback of listeners[name] || []) callback({event:name,id:1,payload:{width:1440,height:900}}); };
    window.__TAURI_INTERNALS__ = { metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:cb=>{callbacks[++n]=cb;return n;},unregisterCallback(){},invoke:async(cmd,args={})=>{
      f.calls.push({cmd,args});
      if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}
      if(cmd==='plugin:event|unlisten')return;
      if(cmd==='plugin:window|is_decorated')return f.decorated;
      if(cmd==='plugin:window|is_maximized')return f.maximized;
      if(cmd==='plugin:window|set_decorations'){if(f.failDecorations){f.failDecorations=false;throw Error('decorations failed');}f.decorated=args.value;emit('tauri://resize');return;}
      if(cmd==='plugin:window|maximize'||cmd==='plugin:window|unmaximize'){f.maximized=cmd.endsWith('|maximize');emit('tauri://resize');return;}
      if(cmd==='plugin:webview|set_webview_zoom'){if(f.failZoom){f.failZoom=false;throw Error('zoom failed');}return;}
      if(cmd==='context_policy')return{context_tokens:32768,output_reserve:4096,system_reserve:2048};
      if(cmd==='stage_plans')return{enabled:false,plans:[]};
      if(cmd==='runtime_tasks')return[{id:'TASK1',conversation_id:'DEMO',mode:'foreground',title:'Przegląd skryptu raportu',status:'completed',created_at:now,updated_at:now,result:'Sprawdzono skrypt i schemat. Propozycja zmiany gotowa do przeglądu.'}];
      if(cmd==='runtime_events')return[{id:1,task_id:'TASK1',conversation_id:'DEMO',kind:'task.started',status:'running',timestamp_utc:now,details:{step:1}},{id:2,task_id:'TASK1',conversation_id:'DEMO',kind:'tool.finished',status:'success',timestamp_utc:now,details:{tool:'read_files'}},{id:3,task_id:'TASK1',conversation_id:'DEMO',kind:'task.completed',status:'completed',timestamp_utc:now,details:{steps:3}}];
      if(cmd==='plugins_list')return{plugins:[],theme_tokens:[]};
      if(cmd==='bootstrap')return{settings,openai:{model:'demo-model',token_present:true},db_path:'DEMO.sqlite3',conversations:[chat],prompts:[{id:'P1',title:'Przegląd zmian',content:'Sprawdź zmiany i zaproponuj weryfikację.'}],proxy_enabled:false,active_conversation_id:null};
      if(cmd==='list_conversations')return args.archived?[]:[chat];
      if(cmd==='get_messages')return[
        {id:'M1',conversation_id:'DEMO',role:'user',content:'Sprawdź skrypt raportu i schemat tabel. Zaproponuj poprawkę, ale jeszcze niczego nie wysyłaj.',status:'success',created_at:now},
        {id:'M2',conversation_id:'DEMO',role:'assistant',content:'Odczytałem skrypt i schemat. Pole `created_at` przechowuje datę utworzenia.\n\nProponuję dodać tę datę do zestawienia i zachować istniejący filtr.\n\n```sql\nSELECT name, created_at\nFROM demo_records\nWHERE active = true;\n```\n\nPrzed zmianą sprawdzimy różnicę i składnię. Wysyłka pozostaje wyłączona.',status:'success',created_at:now,provider:'openai',model:'demo-model'}];
      if(cmd==='usage_summary')return usage;
      if(cmd==='healthcheck')return{ok:true,status_code:200,message:'DEMO',checked_at:now,duration_ms:3};
      if(cmd==='openai_config'||cmd==='check_openai')return{enabled:true,model:'demo-model',token_present:true,ready:true};
      if(cmd==='ssh_profiles_list')return[{id:'SSH1',name:'Serwer demonstracyjny',group:'Demo',target:'demo.example',password:false,username:'demo',port:22,host_key:''}];
      if(cmd==='ssh_terminal_start'||cmd==='local_terminal_start'){f.sessions[args.id]=args.output;setTimeout(()=>{args.output.onmessage({type:'ready'});args.output.onmessage({type:'output',bytes:Array.from(new TextEncoder().encode('DEMO — sesja pokazowa, bez połączenia z serwerem\r\n\r\ndemo@demo:~$ cat report.sql\r\nSELECT name, created_at FROM demo_records;\r\n\r\ndemo@demo:~$ '))});},30);return;}
      if(cmd==='ssh_terminal_close')return;
      if(cmd==='ssh_terminal_resize'||cmd==='ssh_terminal_input'||cmd==='ssh_terminal_share')return;
      if(cmd==='list_documents')return[
        {id:'DOC1',title:'Przegląd zmian przed wdrożeniem',kind:'skill',source_path:'demo/review/SKILL.md',chars:2400,enabled:true,always_include:false,updated_at:now},
        {id:'DOC2',title:'Opis środowiska demonstracyjnego',kind:'reference',source_path:'demo/environment.md',chars:1800,enabled:true,always_include:false,updated_at:now},
        {id:'DOC3',title:'Weryfikuj składnię przed uruchomieniem',kind:'reference',source_path:'zadanie://demo/1',chars:400,enabled:true,status:'confirmed',updated_at:now}];
      return window.__defaultInvoke(cmd,args);
    }};
  });
}
(async()=>{
 const {createServer}=await import(pathToFileURL(root+'/node_modules/vite/dist/node/index.js'));
 const server=await createServer({root,server:{host:'127.0.0.1',port:0,strictPort:false},logLevel:'error'});await server.listen();
 const browser=await chromium.launch({executablePath:process.env.CPT_BROWSER||'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',headless:true});
 try{
  const page=await browser.newPage({viewport:{width:1440,height:1000}});const errors=[];page.on('pageerror',e=>errors.push(e.message));await fixture(page);
  await page.addInitScript(()=>{
   const api=window.__TAURI_INTERNALS__,oldInvoke=api.invoke,oldTransform=api.transformCallback,callbacks={},listeners={};
   const f=window.__updateFixture={calls:[],busy:false,failInstall:true,status:{phase:'available',current_release:'0.5.1+1795800000000',available_release:'0.5.1+1795900000000',notes:'Przykładowa aktualizacja: poprawki czytelności i terminala.',message:'',downloaded:0,total:18000000,changed_files:2,checked_at:null,endpoint:'https://pomoclider.pl/questor/'}};
   const emit=()=>{for(const id of listeners.update_status||[])callbacks[id]({event:'update_status',payload:{...f.status}})};
   f.dataChanged=()=>{for(const id of listeners.data_changed||[])callbacks[id]({event:'data_changed',payload:null})};
   api.transformCallback=cb=>{const id=oldTransform(cb);callbacks[id]=cb;return id};
   api.invoke=async(cmd,args={})=>{
    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(args.handler)}
    if(cmd.startsWith('updates_'))f.calls.push(cmd);
    if(cmd==='updates_status')return{...f.status};if(cmd==='updates_confirm_ready')return;
    if(cmd==='updates_check'){f.status={...f.status,phase:'error',available_release:null,message:'Serwer aktualizacji zwrócił HTTP 404 dla version.txt'};emit();return{...f.status};}
    if(cmd==='updates_download'){f.status.phase='downloading';emit();await new Promise(r=>setTimeout(r,500));f.status={...f.status,phase:'ready',downloaded:f.status.total};emit();return{...f.status};}
    if(cmd==='updates_install'){if(f.failInstall)throw Error('Zamknij połączone terminale przed aktualizacją');f.status.phase='installing';emit();return null;}
    const result=await oldInvoke(cmd,args);if(cmd==='bootstrap')return{...result,active_conversation_id:f.busy?'DEMO':null};return result;
   };
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  const indicator=page.getByRole('button',{name:'Aktualizacje aplikacji',exact:true});await indicator.waitFor();await page.waitForFunction(()=>window.__updateFixture.calls.includes('updates_confirm_ready'));
  await indicator.locator('.update-dot').waitFor();assert.equal(await indicator.locator('.update-dot').count(),1);await indicator.click();const dialog=page.getByRole('dialog',{name:'Aktualizacje aplikacji',exact:true});await dialog.getByText('Przykładowa aktualizacja:',{exact:false}).waitFor();
  await dialog.getByRole('button',{name:'Pobierz aktualizację',exact:true}).click();await dialog.getByRole('progressbar').waitFor();await dialog.getByRole('button',{name:'Zainstaluj i uruchom ponownie',exact:true}).waitFor();
  await page.evaluate(()=>{window.__updateFixture.busy=true;window.__updateFixture.dataChanged()});const install=dialog.getByRole('button',{name:'Zainstaluj i uruchom ponownie',exact:true});await page.waitForFunction(()=>[...document.querySelectorAll('button')].some(b=>b.textContent.includes('Zainstaluj i uruchom ponownie')&&b.disabled));
  await page.evaluate(()=>{window.__updateFixture.busy=false;window.__updateFixture.dataChanged()});await install.waitFor();await page.waitForFunction(()=>[...document.querySelectorAll('button')].some(b=>b.textContent.includes('Zainstaluj i uruchom ponownie')&&!b.disabled));
  await page.screenshot({path:path.join(outputRoot,'updates-ready.png')});
  await install.click();await dialog.getByRole('alert').getByText('Zamknij połączone terminale',{exact:false}).waitFor();assert.equal(await install.isEnabled(),true);
  await page.keyboard.press('Escape');await dialog.waitFor({state:'detached'});assert.equal(await indicator.evaluate(e=>e===document.activeElement),true);await indicator.click();
  await dialog.getByRole('button',{name:'Sprawdź teraz',exact:true}).click();await dialog.getByText('Serwer aktualizacji zwrócił HTTP 404',{exact:false}).waitFor();assert.equal(await dialog.getByRole('button',{name:'Pobierz aktualizację',exact:true}).count(),0);
  await page.setViewportSize({width:850,height:650});const box=await dialog.boundingBox();assert.ok(box.x>=0&&box.x+box.width<=850&&box.y>=0&&box.y+box.height<=650);assert.deepEqual(errors,[]);
  fs.writeFileSync(path.join(outputRoot,'ui-results.json'),JSON.stringify({badge:true,progress:true,agentBusyBlocksInstall:true,backendRefusalShown:true,escapeReturnsFocus:true,httpErrorVisible:true,responsive850:true,errors},null,2));console.log('Updater UI smoke OK');
 }finally{await browser.close();await server.close();}
})().catch(e=>{console.error(e);process.exitCode=1});

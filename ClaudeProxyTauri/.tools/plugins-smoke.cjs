// Smoke test UI (16.11.2026): wtyczki Quaestor — sekcja Ustawienia → Wtyczki, import przez upuszczenie pliku, motyw kolorów,
// wyłączenie aktywnej wtyczki, błąd walidacji, potwierdzenie starszej wersji. Plan: docs/superpowers/plans/2026-11-16-wtyczki-motyw-jezyk.md.
// Uruchomienie (Windows): node .tools\plugins-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/plugins-smoke.cjs (wymaga linuksowego node_modules).
const {chromium}=require('../node_modules/playwright-core');
const {installDefaults}=require('./lib/tauri-mock.cjs');
const assert=require('node:assert/strict');
const fs=require('node:fs');const path=require('node:path');
const executablePath=process.env.CPT_BROWSER||'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe';
const themeText=fs.readFileSync(path.join(__dirname,'..','docs','wtyczki','theme-quaestor.quaestor.json'),'utf8');
const englishText=fs.readFileSync(path.join(__dirname,'..','docs','wtyczki','lang-en.quaestor.json'),'utf8');
(async()=>{
 const {createServer}=await import('vite');
 const server=await createServer({server:{host:'127.0.0.1',port:0,strictPort:false},logLevel:'error'});
 await server.listen();
 const browser=await chromium.launch({executablePath,headless:true});
 try {
  const page=await browser.newPage({viewport:{width:1280,height:800}});const errors=[];page.on('pageerror',error=>errors.push(error.message));
  await installDefaults(page);await page.addInitScript(()=>{
   const now=new Date().toISOString();const callbacks={};let counter=0;
   const TOKENS=['--bg','--sidebar','--surface','--surface-hover','--surface-active','--text','--muted','--faint','--border','--border-subtle','--accent','--accent-hover','--accent-bg','--accent-text','--success','--success-bg','--error','--error-bg','--warning','--warning-bg','--code'];
   const settings={proxy_url:'https://example.invalid',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:true,team_mode:false,team_rounds:1,team_concurrency:2,default_working_directory:'/tmp',color_theme:'default',language:'pl'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const saved=JSON.parse(sessionStorage.getItem('__pf')||'null');if(saved)Object.assign(settings,saved.settings);
   const fixture={calls:[],plugins:saved?saved.plugins:[],settings};window.__pluginsFixture=fixture;
   const listeners={};window.__emit=name=>{const h=listeners[name];if(h!==undefined&&callbacks[h])callbacks[h]({event:name,id:0,payload:null});};
   // Pierwsza klatka z paskiem bocznym: zapisz tekst przycisku Ustawienia.
   window.__firstSidebar=null;new MutationObserver(()=>{if(window.__firstSidebar===null){const b=[...document.querySelectorAll('.sidebar .nav-item')].map(x=>x.textContent).join('|');if(b)window.__firstSidebar=b;}}).observe(document,{subtree:true,childList:true,characterData:true});
   const semver=v=>v.split('.').map(Number);const older=(a,b)=>{const x=semver(a),y=semver(b);for(let i=0;i<3;i++){if(x[i]!==y[i])return x[i]<y[i];}return false;};
   const importText=(text,allow)=>{let m;try{m=JSON.parse(text);}catch{throw 'Plik wtyczki nie jest poprawnym JSON.';}
    if(!['theme','language'].includes(m.type))throw `Nieznany typ wtyczki „${m.type}” (dozwolone: theme, language).`;
    const old=fixture.plugins.find(p=>p.id===m.id);if(old&&!allow&&older(m.version,old.version))throw `DOWNGRADE:${old.version}:${m.version}`;
    const plugin={id:m.id,type:m.type,name:m.name,version:m.version,author:m.author||'',enabled:old?old.enabled:true,payload:m,installed_at:now,updated_at:now};
    fixture.plugins=[...fixture.plugins.filter(p=>p.id!==m.id),plugin];return{plugin,action:old?'updated':'installed',warnings:[]};};
   const reset=id=>{let r=false;if(settings.color_theme===id){settings.color_theme='default';r=true;}if(settings.language===id){settings.language='pl';r=true;}return r;};
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen'){listeners[args.event]=args.handler;return args.handler;}if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings:{...settings},db_path:'FIXTURE.sqlite3',conversations:[],prompts:[],proxy_enabled:true,auto_approve_powershell:false,claude_code:null,active_conversation_id:null,plugins:fixture.plugins.filter(p=>p.enabled),theme_tokens:TOKENS};
    if(cmd==='plugins_list')return{plugins:[...fixture.plugins],theme_tokens:TOKENS};
    if(cmd==='plugin_import_text')return importText(args.text,args.allowDowngrade);
    if(cmd==='plugin_set_enabled'){const p=fixture.plugins.find(x=>x.id===args.id);p.enabled=args.enabled;return{appearance_reset:args.enabled?false:reset(args.id)};}
    if(cmd==='plugin_delete'){fixture.plugins=fixture.plugins.filter(x=>x.id!==args.id);return{appearance_reset:reset(args.id)};}
    if(cmd==='save_appearance_cmd'){Object.assign(settings,{theme:args.theme,color_theme:args.colorTheme,language:args.language});return{...settings};}
    if(cmd==='list_conversations')return[];if(cmd==='get_messages')return[];if(cmd==='usage_summary')return usage;
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_tasks'||cmd==='runtime_events')return[];
    if(['list_documents','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory','mcp_status','conversation_folders'].includes(cmd))return[];
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  const accent=()=>page.evaluate(()=>getComputedStyle(document.documentElement).getPropertyValue('--accent').trim());
  const drop=async(locator,text,name='wtyczka.json')=>{const dt=await page.evaluateHandle(([t,n])=>{const d=new DataTransfer();d.items.add(new File([t],n,{type:'application/json'}));return d;},[text,name]);
   await locator.dispatchEvent('dragover',{dataTransfer:dt});await locator.dispatchEvent('drop',{dataTransfer:dt});};
  // bez wtyczek nie ma widgetu szybkiej zmiany
  assert.equal(await page.locator('.quick-switch').count(),0);
  await page.getByRole('button',{name:'Ustawienia',exact:true}).click();
  const navigation=page.getByRole('navigation',{name:'Sekcje ustawień',exact:true});
  // (a) pusta lista + przycisk instalacji
  await navigation.getByRole('button',{name:'Wtyczki',exact:true}).click();
  const section=page.getByRole('region',{name:'Wtyczki',exact:true});
  await section.getByRole('button',{name:'Zainstaluj wtyczkę…',exact:true}).waitFor();
  await section.getByText('Brak zainstalowanych wtyczek.').waitFor();
  // (b) upuszczenie pliku motywu
  await drop(section.locator('.plugins-panel'),themeText,'theme-quaestor.quaestor.json');
  const row=section.getByRole('listitem').filter({hasText:'Quaestor'});
  await row.waitFor();await row.getByText('Motyw',{exact:true}).waitFor();await row.getByText('1.0.0').waitFor();
  // (c) wybór motywu w Wyglądzie
  assert.equal(await accent(),'#d69b7e');
  await navigation.getByRole('button',{name:'Wygląd',exact:true}).click();
  const appearance=page.getByRole('region',{name:'Wygląd',exact:true});
  await appearance.getByRole('button',{name:'Quaestor',exact:true}).click();
  await page.waitForFunction(()=>getComputedStyle(document.documentElement).getPropertyValue('--accent').trim().toUpperCase()==='#F7861E');
  let saved=await page.evaluate(()=>window.__pluginsFixture.calls.filter(c=>c.cmd==='save_appearance_cmd').at(-1).args);
  assert.equal(saved.colorTheme,'theme-quaestor');
  await appearance.getByRole('button',{name:'Jasny',exact:true}).click();
  await page.waitForFunction(()=>getComputedStyle(document.documentElement).getPropertyValue('--accent').trim().toUpperCase()==='#A94D08');
  saved=await page.evaluate(()=>window.__pluginsFixture.calls.filter(c=>c.cmd==='save_appearance_cmd').at(-1).args);
  assert.deepEqual([saved.theme,saved.colorTheme,saved.language],['light','theme-quaestor','pl']);
  await appearance.getByRole('button',{name:'Ciemny',exact:true}).click();
  await page.waitForFunction(()=>getComputedStyle(document.documentElement).getPropertyValue('--accent').trim().toUpperCase()==='#F7861E');
  // (d) wyłączenie aktywnej wtyczki → powrót do motywu domyślnego
  await navigation.getByRole('button',{name:'Wtyczki',exact:true}).click();
  await row.getByRole('switch',{name:'Włączona: Quaestor'}).click();
  await page.waitForFunction(()=>getComputedStyle(document.documentElement).getPropertyValue('--accent').trim()==='#d69b7e');
  await section.getByText(/domyślny/).waitFor();
  // (e) zły typ → komunikat, lista bez zmian
  await drop(section.locator('.plugins-panel'),JSON.stringify({format:1,id:'w-x',type:'widget',name:'W',version:'1.0.0',data:{}}));
  await section.getByText(/typ wtyczki/).waitFor();
  assert.equal(await section.getByRole('listitem').count(),1);
  // (f) starsza wersja → potwierdzenie w oknie aplikacji
  await drop(section.locator('.plugins-panel'),themeText.replace('"1.0.0"','"0.9.0"'));
  const dialog=page.getByRole('dialog',{name:'Starsza wersja wtyczki'});await dialog.waitFor();
  await dialog.getByRole('button',{name:'Zainstaluj mimo to',exact:true}).click();
  await row.getByText('0.9.0').waitFor();
  const last=await page.evaluate(()=>window.__pluginsFixture.calls.filter(c=>c.cmd==='plugin_import_text').at(-1).args);
  assert.equal(last.allowDowngrade,true);
  // (g) usunięcie z potwierdzeniem w oknie aplikacji
  await row.getByRole('button',{name:'Usuń wtyczkę Quaestor'}).click();
  await page.getByRole('dialog',{name:'Usunąć wtyczkę?'}).getByRole('button',{name:'Usuń',exact:true}).click();
  await section.getByText('Brak zainstalowanych wtyczek.').waitFor();
  // (h) język z wtyczki: przetłumaczony klucz, reszta po polsku (fallback), lang na <html>
  await drop(section.locator('.plugins-panel'),JSON.stringify({format:1,id:'lang-test',type:'language',name:'Test',version:'1.0.0',data:{locale:'en',strings:{'settings.section.ai.title':'AI setup'}}}));
  await section.getByRole('listitem').filter({hasText:'Test'}).waitFor();
  await navigation.getByRole('button',{name:'Wygląd',exact:true}).click();
  await appearance.getByRole('combobox',{name:'Język interfejsu'}).selectOption({label:'Test'});
  await navigation.getByRole('button',{name:'AI setup',exact:true}).waitFor();
  await navigation.getByRole('button',{name:'Praca lokalna',exact:true}).waitFor();
  assert.equal(await page.evaluate(()=>document.documentElement.lang),'en');
  saved=await page.evaluate(()=>window.__pluginsFixture.calls.filter(c=>c.cmd==='save_appearance_cmd').at(-1).args);
  assert.equal(saved.language,'lang-test');
  await appearance.getByRole('combobox',{name:'Język interfejsu'}).selectOption({label:'Polski'});
  await navigation.getByRole('button',{name:'Konfiguracja AI',exact:true}).waitFor();
  assert.equal(await page.evaluate(()=>document.documentElement.lang),'pl');
  // (i) wtyczka lang-en + widget w stopce paska bocznego
  await navigation.getByRole('button',{name:'Wtyczki',exact:true}).click();
  await drop(section.locator('.plugins-panel'),englishText,'lang-en.quaestor.json');
  await section.getByRole('listitem').filter({hasText:'English'}).waitFor();
  const quick=page.locator('.quick-switch > button');
  await quick.waitFor();
  assert.equal((await quick.innerText()).trim(),'PL');
  await quick.click();
  await page.getByRole('menuitemradio',{name:'English'}).click();
  await page.locator('.new-chat').filter({hasText:'New conversation'}).waitFor();
  assert.equal((await quick.innerText()).trim(),'EN');
  await quick.click();
  await page.getByRole('menuitemradio',{name:/^(Light|Jasny)$/}).click();
  await page.waitForFunction(()=>document.documentElement.dataset.theme==='light');
  saved=await page.evaluate(()=>window.__pluginsFixture.calls.filter(c=>c.cmd==='save_appearance_cmd').at(-1).args);
  assert.deepEqual([saved.theme,saved.language],['light','lang-en']);
  await page.keyboard.press('Escape');
  // (j) wyłączenie lang-en → polski i „PL” w widgecie
  await page.locator('.settings-navigation button',{hasText:/^(Plugins|Wtyczki)$/}).click();
  await page.getByRole('switch',{name:/English$/}).click();
  await page.locator('.new-chat').filter({hasText:'Nowa rozmowa'}).waitFor();
  assert.equal((await quick.innerText()).trim(),'PL');
  // (k) wtyczka z błędnym locale (np. z przywróconej kopii bazy) nie wywraca interfejsu
  await drop(section.locator('.plugins-panel'),JSON.stringify({format:1,id:'lang-bad',type:'language',name:'Bad',version:'1.0.0',data:{locale:'en_US',strings:{'app.nowa_rozmowa':'Bad chat'}}}));
  await section.getByRole('listitem').filter({hasText:'Bad'}).waitFor();
  await quick.click();
  await page.getByRole('menuitemradio',{name:'Bad'}).click();
  await page.locator('.new-chat').filter({hasText:'Bad chat'}).waitFor();
  await section.getByRole('listitem').first().waitFor();
  // (l) lista wtyczek odświeża się po zmianie z zewnątrz (np. import pakietu konfiguracji)
  await page.evaluate(()=>{const f=window.__pluginsFixture;f.plugins=[...f.plugins,{id:'theme-ext',type:'theme',name:'Ext',version:'1.0.0',author:'',enabled:true,payload:{format:1,id:'theme-ext',type:'theme',name:'Ext',version:'1.0.0',data:{dark:{'--bg':'#123456','--accent':'url(https://example.invalid/x)'},light:{'--bg':'#123456','--accent':'url(https://example.invalid/x)'}}},installed_at:'',updated_at:'1'}];window.__emit('data_changed');});
  await page.locator('.settings-navigation button',{hasText:/^(Plugins|Wtyczki)$/}).click();
  await page.locator('.plugin-list li',{hasText:'Ext'}).waitFor();
  // (q) wartość koloru spoza dozwolonego wzorca (np. z przywróconej bazy) nie trafia do CSS
  await quick.click(); await page.getByRole('menuitemradio',{name:'Ext'}).click();
  await page.waitForFunction(()=>getComputedStyle(document.documentElement).getPropertyValue('--bg').trim()==='#123456');
  assert.ok(!(await accent()).includes('url('),'url() w --accent');
  // (m) kafelki motywu pokazują kolory bieżącego trybu
  await page.locator('.settings-navigation button',{hasText:/^(Appearance|Wygląd)$/}).click();
  await page.locator('.theme-option').first().click();
  await page.waitForFunction(()=>document.documentElement.dataset.theme==='light');
  assert.equal(await page.locator('.color-theme-option').first().locator('i').first().evaluate(e=>getComputedStyle(e).backgroundColor),'rgb(250, 249, 246)');
  assert.equal(await page.locator('.color-theme-option[aria-pressed="true"]').count(),1);
  // (n) widget: klawiatura i fokus
  await quick.focus(); await page.keyboard.press('Enter');
  await page.waitForFunction(()=>document.activeElement?.getAttribute('role')==='menuitemradio');
  const first=await page.evaluate(()=>document.activeElement.textContent);
  await page.keyboard.press('ArrowDown');
  assert.notEqual(await page.evaluate(()=>document.activeElement.textContent),first);
  assert.equal(await page.locator('.quick-switch-menu [role="group"]').count()>=2,true);
  await page.keyboard.press('Escape');
  await page.waitForFunction(()=>document.activeElement?.closest('.quick-switch')&&document.activeElement.getAttribute('aria-haspopup')==='menu');
  // (o) id wtyczki w formie locale z regionem
  await page.locator('.settings-navigation button',{hasText:/^(Plugins|Wtyczki)$/}).click();
  await drop(page.locator('.plugins-panel'),JSON.stringify({format:1,id:'pt-br',type:'language',name:'Português',version:'1.0.0',data:{locale:'pt-BR',strings:{'app.nowa_rozmowa':'Nova conversa','app.ustawienia':'Configurações'}}}));
  await page.locator('.plugin-list li',{hasText:'Português'}).waitFor();
  await quick.click(); await page.getByRole('menuitemradio',{name:'Português'}).click();
  await page.locator('.new-chat').filter({hasText:'Nova conversa'}).waitFor();
  // (p) ponowny import aktywnego języka podmienia słownik od razu
  await drop(page.locator('.plugins-panel'),JSON.stringify({format:1,id:'pt-br',type:'language',name:'Português',version:'1.1.0',data:{locale:'pt-BR',strings:{'app.ustawienia':'Configurações'}}}));
  await page.locator('.new-chat').filter({hasText:'Nowa rozmowa'}).waitFor();
  // (r) po ponownym uruchomieniu pierwsza klatka jest już w wybranym języku
  await page.evaluate(()=>sessionStorage.setItem('__pf',JSON.stringify({plugins:window.__pluginsFixture.plugins,settings:window.__pluginsFixture.settings})));
  await page.reload();
  await page.locator('.new-chat').waitFor();
  const firstFrame=await page.evaluate(()=>window.__firstSidebar);
  assert.ok(firstFrame.includes('Configurações')&&!firstFrame.includes('Ustawienia'),'pierwsza klatka: '+firstFrame);
  await page.evaluate(()=>sessionStorage.removeItem('__pf'));
  assert.deepEqual(errors,[]);
  console.log(JSON.stringify({emptyList:true,dropImport:true,colorTheme:true,disableResets:true,validationError:true,downgradeConfirm:true,deleteConfirm:true,language:true,quickSwitch:true,minorFixes:true,pageErrors:errors},null,2));
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

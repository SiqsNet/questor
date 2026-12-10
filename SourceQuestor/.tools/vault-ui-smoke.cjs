// Smoke test UI (22.11.2026): Ustawienia → Sejf poświadczeń. Dodawanie loginu z hasłem i tokenu, lista bez wartości sekretów, edycja z pustym polem hasła
// (zachowuje wartość), usuwanie z potwierdzeniem. Frontend nigdy nie dostaje wartości sekretu (komenda vault_list ich nie zwraca).
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/vault-ui-smoke.cjs (z kopii z linuksowym node_modules).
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
   const fixture={calls:[],items:[]};window.__fixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:(event)=>{listeners[event]=[];}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}
    if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations:[],prompts:[],proxy_enabled:true,auto_approve_powershell:false,claude_code:null,active_conversation_id:null};
    if(cmd==='list_conversations')return[];if(cmd==='usage_summary')return usage;
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='vault_list')return JSON.parse(JSON.stringify(fixture.items));
    if(cmd==='vault_save'){
     if(args.name==='zle')throw new Error('Nazwa: 1–40 znaków, małe litery, cyfry, myślnik i podkreślenie (np. grafana-admin).');
     const item={id:args.id??('C'+(fixture.items.length+1)),name:args.name.toLowerCase(),kind:args.kind,origin:args.origin,username:args.username,created_at:now,updated_at:now,last_used_at:null};
     fixture.items=args.id?fixture.items.map(i=>i.id===args.id?{...i,...item}:i):[...fixture.items,item];return JSON.parse(JSON.stringify(fixture.items));}
    if(cmd==='vault_delete'){fixture.items=fixture.items.filter(i=>i.id!==args.id);return JSON.parse(JSON.stringify(fixture.items));}
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto(app.url);
  await page.getByRole('button',{name:'Ustawienia',exact:true}).click();
  await page.getByRole('navigation',{name:'Sekcje ustawień',exact:true}).getByRole('button',{name:/Sejf poświadczeń/}).click();
  const V=page.locator('.vault-settings');
  await V.getByText('Sejf jest pusty.',{exact:false}).waitFor();
  // Dodanie loginu z hasłem.
  await V.getByRole('button',{name:'Dodaj poświadczenie'}).click();
  await V.getByLabel(/^Nazwa/).fill('Grafana-Admin');
  await V.getByLabel('Adres strony').fill('https://grafana.example:3000/login');
  await V.getByLabel('Login',{exact:true}).fill('admin');
  const password=V.getByLabel('Hasło',{exact:true});
  assert.equal(await password.getAttribute('type'),'password','pole hasła jest zamaskowane');
  await password.fill('Sup3rTajne!');
  await V.getByRole('button',{name:'Zapisz',exact:true}).click();
  await page.getByText('Zapisano poświadczenie.').waitFor();
  const saved=await page.evaluate(()=>window.__fixture.calls.find(c=>c.cmd==='vault_save').args);
  assert.deepEqual(saved,{id:null,name:'Grafana-Admin',kind:'login',origin:'https://grafana.example:3000/login',username:'admin',secret:'Sup3rTajne!'});
  const row=V.locator('li',{hasText:'grafana-admin'});
  await row.waitFor();
  assert.ok(!(await page.locator('.vault-settings').innerText()).includes('Sup3rTajne'),'lista nie pokazuje sekretu');
  // Token: bez pola loginu.
  await V.getByRole('button',{name:'Dodaj poświadczenie'}).click();
  await V.getByLabel('Rodzaj').selectOption('token');
  assert.equal(await V.getByLabel('Login',{exact:true}).count(),0);
  await V.getByLabel(/^Nazwa/).fill('api');await V.getByLabel('Adres strony').fill('https://api.example');await V.getByLabel('Token',{exact:true}).fill('tok-abc');
  await V.getByRole('button',{name:'Zapisz',exact:true}).click();
  await page.locator('.vault-settings li',{hasText:'api'}).first().waitFor();
  // Błąd walidacji z backendu widoczny.
  await V.getByRole('button',{name:'Dodaj poświadczenie'}).click();
  await V.getByLabel(/^Nazwa/).fill('zle');await V.getByLabel('Adres strony').fill('https://x.example');await V.getByLabel('Login',{exact:true}).fill('u');await V.getByLabel('Hasło',{exact:true}).fill('p');
  await V.getByRole('button',{name:'Zapisz',exact:true}).click();
  await page.getByRole('alert').filter({hasText:'Nazwa: 1–40'}).waitFor();
  await V.getByRole('button',{name:'Anuluj'}).click();
  // Edycja z pustym hasłem zachowuje wartość (secret pusty w wywołaniu).
  await V.getByRole('button',{name:'Edytuj poświadczenie grafana-admin'}).click();
  assert.equal(await V.getByLabel('Hasło',{exact:true}).inputValue(),'','pole hasła przy edycji jest puste');
  await V.getByLabel('Login',{exact:true}).fill('admin2');
  await V.getByRole('button',{name:'Zapisz',exact:true}).click();
  await page.waitForFunction(()=>window.__fixture.calls.some(c=>c.cmd==='vault_save'&&c.args.id==='C1'&&c.args.secret===''&&c.args.username==='admin2'));
  // Usuwanie z potwierdzeniem.
  await V.getByRole('button',{name:'Usuń poświadczenie api'}).click();
  assert.equal(await page.evaluate(()=>window.__fixture.calls.some(c=>c.cmd==='vault_delete')),false,'pierwsze kliknięcie nie usuwa');
  await V.getByRole('button',{name:'Potwierdź usunięcie'}).click();
  await page.waitForFunction(()=>window.__fixture.items.length===1);
  assert.deepEqual(errors,[]);
  console.log('vault-ui-smoke: OK');
 } finally { await app.close(); }
})().catch(error=>{console.error(error);process.exitCode=1;});

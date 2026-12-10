// Smoke test UI (15.11.2026): panel rozmów — foldery, przeciąganie rozmów (kolejność, folder, przypięte), zwijanie, marka Quaestor.
// Uruchomienie (Windows): node .tools\conversation-folders-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/conversation-folders-smoke.cjs (z kopii w .linux-build).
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
   const conv=(id,title,sort)=>({id,title,updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'chat',provider:'openai',folder_id:null,sort_order:sort});
   const db={conversations:[conv('A','Alfa',0),conv('B','Beta',1),conv('C','Gamma',2)],folders:[]};let fid=0;
   const fixture={calls:[],db};window.__cfFixture=fixture;
   const sorted=()=>db.conversations.slice().sort((a,b)=>Number(b.pinned)-Number(a.pinned)||a.sort_order-b.sort_order);
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:()=>++counter,unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args:JSON.parse(JSON.stringify(args))});
    if(cmd==='plugin:event|listen')return args.handler;if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'F',conversations:sorted().map(c=>({...c})),folders:db.folders.map(f=>({...f})),prompts:[],proxy_enabled:false,auto_approve_powershell:false,claude_code:null,active_conversation_id:null,openai:{token_present:true,model:'g'},openrouter:{token_present:false,model:''},proxy_alternative:'openai'};
    if(cmd==='list_conversations')return args.archived?[]:sorted().map(c=>({...c}));
    if(cmd==='conversation_folders')return db.folders.map(f=>({...f}));
    if(cmd==='folder_save'){if(args.folderId){db.folders.find(f=>f.id===args.folderId).name=args.name;return{id:args.folderId,name:args.name};}const f={id:'F'+(++fid),name:args.name,collapsed:false};db.folders.push(f);return{...f};}
    if(cmd==='folder_collapse'){db.folders.find(f=>f.id===args.folderId).collapsed=args.collapsed;return;}
    if(cmd==='folder_delete'){db.folders=db.folders.filter(f=>f.id!==args.folderId);db.conversations.forEach(c=>{if(c.folder_id===args.folderId)c.folder_id=null;});return;}
    if(cmd==='conversation_move'){const c=db.conversations.find(c=>c.id===args.conversationId);c.pinned=args.pinned;if(args.folderId)c.folder_id=args.folderId;else if(!args.pinned)c.folder_id=null;args.order.forEach((id,i)=>{db.conversations.find(c=>c.id===id).sort_order=i;});return;}
    if(cmd==='update_conversation'){const c=db.conversations.find(c=>c.id===args.id);if(args.pinned!=null)c.pinned=args.pinned;return;}
    if(cmd==='usage_summary')return{requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
    if(cmd==='list_documents')return[];
    if(['runtime_tasks','runtime_events','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory','mcp_status','get_messages'].includes(cmd))return[];
    return window.__defaultInvoke(cmd,args);}};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  // Marka i tytuł.
  await page.locator('.brand strong').filter({hasText:'Quaestor'}).waitFor();
  assert.equal(await page.title(),'Quaestor');
  const titles=async(selector)=>page.locator(selector+' .conversation-main strong').allInnerTexts();
  const loose='[data-section="none"]';
  assert.deepEqual(await titles(loose),['Alfa','Beta','Gamma']);
  const center=async(locator)=>{const b=await locator.boundingBox();return{x:b.x+b.width/2,y:b.y+b.height/2,h:b.height,top:b.y};};
  async function drag(from,to,dy=0){const a=await center(from);const b=await center(to);await page.mouse.move(a.x,a.y);await page.mouse.down();await page.mouse.move(a.x,a.y+10,{steps:3});await page.mouse.move(b.x,b.y+dy,{steps:10});await page.mouse.up();}
  const row=(title)=>page.locator('.conversation-drag').filter({hasText:title}).first();
  // 1. Kolejność: Gamma przed Alfę.
  await drag(row('Gamma'),row('Alfa'),-8);
  await page.waitForFunction(()=>window.__cfFixture.calls.some(c=>c.cmd==='conversation_move'));
  assert.deepEqual(await titles(loose),['Gamma','Alfa','Beta']);
  let mv=await page.evaluate(()=>window.__cfFixture.calls.filter(c=>c.cmd==='conversation_move').at(-1).args);
  assert.deepEqual(mv,{conversationId:'C',pinned:false,folderId:null,order:['C','A','B']});
  // Klik po przeciągnięciu nie otwiera rozmowy, zwykły klik działa.
  assert.ok(!(await page.evaluate(()=>window.__cfFixture.calls.some(c=>c.cmd==='get_messages'&&c.args.conversationId==='C'))));
  // 2. Nowy folder (Enter w oknie) i przeciągnięcie rozmowy na nagłówek folderu.
  await page.getByRole('button',{name:'Nowy folder'}).click();
  await page.getByRole('dialog',{name:'Nowy folder'}).locator('input').fill('Projekty');
  await page.keyboard.press('Enter');
  const folder=page.locator('[aria-label="Folder Projekty"]');
  await folder.waitFor();
  await drag(row('Beta'),folder.locator('.conversation-folder-head'));
  await page.waitForFunction(()=>window.__cfFixture.db.conversations.find(c=>c.id==='B').folder_id==='F1');
  assert.deepEqual(await titles('[aria-label="Folder Projekty"]'),['Beta']);
  assert.deepEqual(await titles(loose),['Gamma','Alfa']);
  // 3. Przypięte: pierwsze z menu, potem przeciąganie do sekcji „Przypięte” i z niej.
  await row('Alfa').hover();
  await page.getByRole('button',{name:'Opcje rozmowy Alfa'}).click();
  await page.locator('.context-menu').getByRole('button',{name:'Przypnij'}).click();
  const pinned=page.locator('[data-section="pinned"]');await pinned.waitFor();
  await drag(row('Gamma'),row('Alfa'),-8);
  await page.waitForFunction(()=>window.__cfFixture.db.conversations.find(c=>c.id==='C').pinned===true);
  assert.deepEqual(await titles('[data-section="pinned"]'),['Gamma','Alfa']);
  await drag(row('Gamma'),page.locator(loose),0);
  await page.waitForFunction(()=>window.__cfFixture.db.conversations.find(c=>c.id==='C').pinned===false);
  assert.deepEqual(await titles('[data-section="pinned"]'),['Alfa']);
  // 4. Zwijanie folderu i przeciągnięcie na zwinięty folder.
  await folder.locator('.conversation-folder-toggle').click();
  await page.waitForFunction(()=>window.__cfFixture.calls.some(c=>c.cmd==='folder_collapse'&&c.args.collapsed===true));
  assert.equal(await folder.locator('.conversation-drag').count(),0);
  await drag(row('Gamma'),folder.locator('.conversation-folder-head'));
  await page.waitForFunction(()=>window.__cfFixture.db.conversations.find(c=>c.id==='C').folder_id==='F1');
  assert.equal(await folder.locator('.conversation-folder-toggle small').innerText(),'2');
  // 5. Usunięcie folderu: rozmowy wracają do listy bez folderu.
  await folder.getByRole('button',{name:'Usuń folder Projekty'}).click();
  await page.getByRole('dialog',{name:'Usunąć folder?'}).waitFor();
  await page.keyboard.press('Enter');
  await folder.waitFor({state:'detached'});
  assert.deepEqual((await titles(loose)).sort(),['Beta','Gamma']);
  // 6. Wyszukiwanie: płaska lista.
  await page.getByPlaceholder(/Szukaj/).first().fill('a');
  assert.equal(await page.locator('[data-section]').count(),0);
  assert.deepEqual(errors,[]);
  console.log('conversation-folders-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

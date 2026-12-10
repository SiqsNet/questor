// Smoke test UI: debata dostawców AI (13.11.2026, plan docs/superpowers/plans/2026-11-13-debata.md, zadanie 8).
// Sprawdza: przełącznik i ustawienia debaty (zapis z moderatorem Claude Code), panel z rundą, decyzjami i kosztem,
// kartę odczytu „Debata · odczyt (OpenAI)” z „Wykonaj”, blokadę wysłania w trakcie debaty, „Zatrzymaj”,
// „Zleć poprawki” (debate_fix → send_message z tekstem poprawek), przełącznik w rozmowie z Claude Code
// oraz uczestnika „Claude Code” tylko przy włączonej integracji.
// Uruchomienie (Windows): node .tools\debate-smoke.cjs
// Linux: CPT_BROWSER=/usr/bin/microsoft-edge node .tools/debate-smoke.cjs (z kopii w .linux-build).
const {chromium}=require('../node_modules/playwright-core');
const {installDefaults}=require('./lib/tauri-mock.cjs');
const assert=require('node:assert/strict');
const executablePath=process.env.CPT_BROWSER||'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe';

function fixtureScript(options){
 const now=new Date().toISOString();const callbacks={};let counter=0;
 const settings={proxy_url:'',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:false,team_mode:false,team_rounds:1,team_concurrency:2,default_working_directory:'/tmp'};
 const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
 const conversations=[
  {id:'A',title:'Rozmowa agenta',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'local',provider:'openai'},
  {id:'C',title:'Rozmowa Claude Code',updated_at:now,pinned:false,archived:false,working_directory:'/tmp',mode:'chat',provider:'claude_code'},
 ];
 const provider={token_present:true,model:'gpt-fixture'};
 const claudeCode={enabled:options.claudeCode,platform:'auto',binary:'',model:'claude-opus-5-5',effort:'high',permission_mode:'manual',allowed_tools:[],add_dirs:[],max_budget_usd:5,timeout_minutes:30,system_append:''};
 const debateSettings={enabled:false,a_provider:'openai',a_model:'',b_provider:'openrouter',b_model:'',moderator:'none',moderator_model:'',max_rounds:4};
 const stance=(d,v,o)=>JSON.stringify({decyzja:d,akceptowana_wersja:null,ocena:o,poprawki:['popraw konfigurację'],zastrzeżenia:[],pewność:0.7});
 const state={id:'D1',status:'running',running:true,round:1,max_rounds:4,settings:debateSettings,cost_usd:0.0123,result_message_id:'res1',error:null,created_at:now,updated_at:now,speaking:['A'],reads:[],
  turns:[{id:'t1',round:0,speaker:'A',provider:'openai',model:null,decision:'propose',version:'A0',accepted_version:null,payload:stance('proponuję','A0','OCENA_A0'),error:null,read_tool_run_id:null,cost_usd:0.006,created_at:now},
   {id:'t2',round:0,speaker:'B',provider:'openrouter',model:null,decision:'propose',version:'B0',accepted_version:null,payload:stance('proponuję','B0','OCENA_B0'),error:null,read_tool_run_id:null,cost_usd:0.0063,created_at:now}]};
 const messages=[
  {id:'u1',conversation_id:'A',role:'user',content:'Uruchom usługę',status:'success',created_at:now,action:null,provider:'openai',model:null},
  {id:'f1',conversation_id:'A',role:'assistant',content:'Usługa działa',status:'success',created_at:now,action:null,provider:'openai',model:'gpt-fixture'},
  {id:'r1',conversation_id:'A',role:'assistant',content:'Debata · odczyt (OpenAI)',status:'success',created_at:now,provider:'debate',model:null,
   action:{id:'read1',type:'debate_read',explanation:'Uczestnik debaty A (OpenAI): stan usługi. Polecenie zaproponowane przez uczestnika debaty.',script:'systemctl status x',working_directory:'',status:'pending_approval',stdout:'',stderr:'',exit_code:null}},
  {id:'res1',conversation_id:'A',role:'assistant',content:'**Debata · wynik**\n\nStatus: zgoda — wersja B0, runda 1\n\n**Poprawki**\n\n1. popraw konfigurację',status:'success',created_at:now,action:null,provider:'debate',model:null},
 ];
 const fixture={calls:[],state,messages};window.__debateFixture=fixture;
 window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
 window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
  fixture.calls.push({cmd,args});
  if(cmd==='plugin:event|listen')return args.handler;if(cmd==='plugin:event|unlisten')return;
  if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations,prompts:[],proxy_enabled:false,auto_approve_powershell:false,claude_code:claudeCode,active_conversation_id:null,openai:provider,openrouter:{token_present:true,model:'z/fixture'},proxy_alternative:'openai'};
  if(cmd==='claude_code_config')return claudeCode;
  if(cmd==='list_conversations')return args.archived?[]:conversations;
  if(cmd==='get_messages')return args.id==='A'||args.conversationId==='A'?fixture.messages:[];
  if(cmd==='debate_settings')return{...debateSettings};
  if(cmd==='save_debate_settings'){Object.assign(debateSettings,args.settings);return{settings:{...debateSettings},warning:null};}
  if(cmd==='debate_state')return args.conversationId==='A'?fixture.state:null;
  if(cmd==='stop_debate'){fixture.state={...fixture.state,status:'stopped',running:false,speaking:[]};return;}
  if(cmd==='debate_lessons_draft')return[{title:'Restart po zmianie konfiguracji',content:'**Co działa:** systemctl reload x'},{title:'Drugi wniosek',content:'treść'}];
  if(cmd==='debate_lessons_save')return args.lessons.length;
  if(cmd==='debate_fix')return 'Wykonaj poprawki uzgodnione w debacie (13.11.2026 10:00): 1) popraw konfigurację';
  if(cmd==='approve_action'){fixture.messages=fixture.messages.map(m=>m.action&&m.action.id===args.id?{...m,action:{...m.action,status:'success',stdout:'active (running)',exit_code:0}}:m);return;}
  if(cmd==='send_message'){if(fixture.state.running)throw 'Trwa debata. Zatrzymaj ją albo poczekaj na wynik.';return;}
  if(cmd==='update_conversation'){return;}
  if(cmd==='usage_summary')return usage;
  if(cmd==='runtime_tasks'||cmd==='runtime_events')return[];
  if(cmd==='context_policy')return{context_tokens:262144,output_reserve:4096,system_reserve:2048};
  if(['list_documents','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory','mcp_status'].includes(cmd))return[];
  return window.__defaultInvoke(cmd,args);
 }};
}

(async()=>{
 const {createServer}=await import('vite');
 const server=await createServer({server:{host:'127.0.0.1',port:0,strictPort:false},logLevel:'error'});
 await server.listen();
 const url='http://127.0.0.1:'+server.httpServer.address().port;
 const browser=await chromium.launch({executablePath,headless:true});
 try {
  const page=await browser.newPage({viewport:{width:1440,height:1000}});const errors=[];page.on('pageerror',error=>errors.push(error.message));
  await installDefaults(page);await page.addInitScript(fixtureScript,{claudeCode:true});
  await page.goto(url);
  await page.getByRole('button',{name:/Rozmowa agenta/}).first().click();
  // 0. Okno „Rozmowa modeli” otwiera się samo przy trwającej debacie: wypowiedzi A i B jak czat, na kogo czekamy.
  const talk=page.getByRole('dialog',{name:'Rozmowa modeli'});
  await talk.waitFor();
  const talkText=await talk.innerText();
  for(const needle of ['OCENA_A0','OCENA_B0','A0','B0','RUNDA 0']) assert.ok(talkText.toUpperCase().includes(needle),needle+': '+talkText);
  assert.match(talkText,/czekam na: OpenAI \(\d+:\d\d\)/,talkText);
  await talk.getByRole('button',{name:'Zamknij'}).first().click();
  await talk.waitFor({state:'detached'});
  const calls=cmd=>page.evaluate(c=>window.__debateFixture.calls.filter(x=>x.cmd===c).map(x=>x.args),cmd);
  // 1. Przełącznik i ustawienia: włączenie + moderator Claude Code.
  const toggle=page.getByRole('checkbox',{name:'Debata po zakończeniu pracy'});
  await toggle.waitFor();
  await toggle.check();
  // Konfiguracja w oknie modalnym: prawy przycisk myszy na przełączniku.
  await toggle.click({button:'right'});
  const modal=page.getByRole('dialog',{name:'Ustawienia debaty'});
  await modal.waitFor();
  await modal.getByRole('combobox',{name:'Moderator debaty'}).selectOption('claude_code');
  await page.waitForFunction(()=>window.__debateFixture.calls.some(c=>c.cmd==='save_debate_settings'&&c.args.settings.moderator==='claude_code'));
  const saved=(await calls('save_debate_settings')).at(-1);
  assert.equal(saved.settings.enabled,true,JSON.stringify(saved));
  assert.equal(saved.conversationId,'A');
  const participantA=page.getByRole('combobox',{name:'Uczestnik A debaty'});
  assert.ok(await participantA.locator('option[value="claude_code"]').count(),'Claude Code jako uczestnik przy włączonej integracji');
  await page.keyboard.press('Escape');
  await modal.waitFor({state:'detached'});
  assert.match(await page.locator('.debate-inline').innerText(),/OpenAI vs OpenRouter · 4 r\. · mod\. Claude Code/);
  // 2. Jeden blok debaty w rozmowie (bez osobnego paska nad polem promptu): runda, na kogo czekamy, koszt, Zatrzymaj.
  const panel=page.getByRole('status',{name:'Stan debaty'});
  assert.equal(await panel.count(),1,'jeden blok debaty');
  const panelText=await panel.innerText();
  assert.match(panelText,/runda 1\/4/i,panelText);
  assert.match(panelText,/czekam na: OpenAI \(\d+:\d\d\)/,panelText);
  assert.match(panelText,/0[.,]0123/,panelText);
  assert.equal(await page.locator('.composer-region [aria-label="Stan debaty"]').count(),0,'brak paska debaty nad polem promptu');
  await panel.getByRole('button',{name:'Rozmowa modeli'}).click();
  await talk.waitFor();
  await page.keyboard.press('Escape');
  await talk.waitFor({state:'detached'});
  // 3. Karta odczytu: etykieta i „Wykonaj” → approve_action.
  await page.getByText('Debata · odczyt (OpenAI)').first().waitFor();
  const card=page.locator('.debate-read-card');
  await card.getByRole('button',{name:'Wykonaj',exact:true}).click();
  await page.waitForFunction(()=>window.__debateFixture.calls.some(c=>c.cmd==='approve_action'&&c.args.id==='read1'));
  // 4. Blokada wysłania w trakcie debaty.
  const box=page.getByRole('textbox',{name:'Wiadomość do modelu'});
  await box.fill('Nowe pytanie');await box.press('Enter');
  await page.getByText('Trwa debata. Zatrzymaj ją albo poczekaj na wynik.').first().waitFor();
  // 5. Zatrzymaj → stop_debate; potem „Zleć poprawki” → debate_fix + send_message z tekstem poprawek.
  await panel.getByRole('button',{name:'Zatrzymaj'}).click();
  await page.waitForFunction(()=>window.__debateFixture.calls.some(c=>c.cmd==='stop_debate'&&c.args.debateId==='D1'));
  await page.waitForFunction(()=>{const b=document.querySelector('[aria-label="Stan debaty"]');return b&&b.textContent.includes('Debata zakończona')&&b.textContent.includes('Pokaż wynik');});
  const fix=page.getByRole('button',{name:'Zleć poprawki'});
  await page.waitForFunction(()=>{const b=[...document.querySelectorAll('button')].find(x=>x.textContent.includes('Zleć poprawki'));return b&&!b.disabled;});
  await fix.click();
  await page.waitForFunction(()=>window.__debateFixture.calls.some(c=>c.cmd==='send_message'&&String(c.args.prompt).startsWith('Wykonaj poprawki uzgodnione w debacie')));
  assert.ok((await calls('debate_fix')).some(a=>a.debateId==='D1'));
  // „Zapisz wnioski”: propozycja od autora wyniku, edycja, usunięcie jednego, zapis w bibliotece.
  await page.getByRole('button',{name:'Zapisz wnioski'}).click();
  const lessons=page.getByRole('dialog',{name:'Zapisz wnioski z debaty'});
  await lessons.getByRole('textbox',{name:'Tytuł wniosku 1'}).waitFor();
  assert.equal(await lessons.getByRole('textbox',{name:'Tytuł wniosku 1'}).inputValue(),'Restart po zmianie konfiguracji');
  await lessons.getByRole('textbox',{name:'Tytuł wniosku 1'}).fill('Reload zamiast restartu');
  await lessons.getByRole('button',{name:'Usuń wniosek 2'}).click();
  await lessons.getByRole('button',{name:'Zapisz w bibliotece'}).click();
  await lessons.waitFor({state:'detached'});
  const savedLessons=(await calls('debate_lessons_save')).at(-1);
  assert.deepEqual(savedLessons,{debateId:'D1',lessons:[{title:'Reload zamiast restartu',content:'**Co działa:** systemctl reload x'}]});
  await page.getByText('Zapisano wnioski: 1').waitFor();
  // „Poddaj debacie” przy ostatniej odpowiedzi asystenta.
  assert.ok(await page.getByRole('button',{name:'Poddaj debacie'}).count(),'przycisk Poddaj debacie');
  // 6. Rozmowa z Claude Code: przełącznik widoczny.
  await page.getByRole('button',{name:/Rozmowa Claude Code/}).first().click();
  await page.getByRole('checkbox',{name:'Debata po zakończeniu pracy'}).waitFor();
  assert.deepEqual(errors,[]);
  // 7. Integracja Claude Code wyłączona: brak opcji „Claude Code” u uczestnika.
  const page2=await browser.newPage({viewport:{width:1440,height:1000}});
  await installDefaults(page2);await page2.addInitScript(fixtureScript,{claudeCode:false});
  await page2.goto(url);
  await page2.getByRole('button',{name:/Rozmowa agenta/}).first().click();
  await page2.getByRole('dialog',{name:'Rozmowa modeli'}).waitFor();await page2.keyboard.press('Escape');
  await page2.getByRole('checkbox',{name:'Debata po zakończeniu pracy'}).check();
  await page2.getByRole('button',{name:'Ustawienia debaty'}).click();
  await page2.getByRole('combobox',{name:'Uczestnik A debaty'}).waitFor();
  assert.equal(await page2.getByRole('combobox',{name:'Uczestnik A debaty'}).locator('option[value="claude_code"]').count(),0,'bez integracji brak Claude Code');
  console.log('debate-smoke: OK');
 } finally { await browser.close(); await server.close(); }
})().catch(error=>{console.error(error);process.exit(1);});

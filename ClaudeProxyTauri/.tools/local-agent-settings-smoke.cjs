const {chromium}=require('../node_modules/playwright-core');
const {installDefaults}=require('./lib/tauri-mock.cjs');
const assert=require('node:assert/strict');
(async()=>{
 const {createServer}=await import('vite');const server=await createServer({server:{host:'127.0.0.1',port:0,strictPort:false},logLevel:'error'});await server.listen();
 const browser=await chromium.launch({executablePath:process.env.CPT_BROWSER||'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',headless:true});
 try {
  const page=await browser.newPage({viewport:{width:1440,height:1100}});const errors=[];page.on('pageerror',e=>errors.push(e.message));
  await installDefaults(page);await page.addInitScript(()=>{
   const callbacks={};let n=0;const f={calls:[],claude:{enabled:true,platform:'auto',binary:'',model:'opus',effort:'high',permission_mode:'manual',allowed_tools:[],add_dirs:[],max_budget_usd:5,timeout_minutes:30,system_append:''},codex:{enabled:false,binary:'',model:'',effort:'high',permission_mode:'manual',add_dirs:[],timeout_minutes:30,system_append:''}};window.__agents=f;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:cb=>{callbacks[++n]=cb;return n;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    f.calls.push({cmd,args});if(cmd==='plugin:event|listen')return args.handler;if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings:{proxy_url:'',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:false,team_mode:false,team_rounds:1,team_concurrency:2,default_working_directory:''},db_path:'fixture',conversations:[],prompts:[],proxy_enabled:false,claude_code:f.claude,codex:f.codex,openai:{model:'',token_present:false},openrouter:{model:'',token_present:false},auto_approve_powershell:false};
    if(cmd==='claude_code_config')return structuredClone(f.claude);if(cmd==='codex_config')return structuredClone(f.codex);
    if(cmd==='save_claude_code_config'){f.claude=structuredClone(args.config);return f.claude;}if(cmd==='save_codex_config'){f.codex=structuredClone(args.config);return f.codex;}
    if(cmd==='check_claude_code'||cmd==='check_codex')return{binary:'fixture',version:'fixture',login_ok:true,model:'fixture',error:null};
    if(cmd==='privacy_pseudonyms')return true;
    if(cmd==='usage_summary')return{requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
    if(['list_conversations','list_documents','jobs_list','team_runs','mcp_servers','ssh_profiles_list','list_project_memory','runtime_tasks','runtime_events'].includes(cmd))return [];
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  await page.getByRole('button',{name:'Ustawienia',exact:true}).click();
  const navigation=page.getByRole('navigation',{name:'Sekcje ustawień'});
  for(const [name,agent] of [['Codex','codex'],['Claude Code','claude']]) {
   await navigation.getByRole('button',{name,exact:true}).click();const panel=page.getByRole('region',{name,exact:true});
   await panel.getByLabel('Model',{exact:true}).fill(agent==='codex'?'gpt-fixture':'sonnet');
   await panel.getByLabel('Limit czasu (minuty)',{exact:true}).fill('42');
   await panel.getByLabel('Dopisek do promptu systemowego (opcjonalnie)',{exact:true}).fill('Instrukcja '+name);
   await panel.getByRole('button',{name:'Zapisz '+name,exact:true}).click();
   await panel.getByText('Zapisano ustawienia '+name+'.',{exact:true}).waitFor();
   await panel.getByRole('button',{name:'Sprawdź',exact:true}).click();
   await panel.getByText(new RegExp(name+' fixture działa')).waitFor();
  }
  const configs=await page.evaluate(()=>window.__agents);
  assert.equal(configs.codex.model,'gpt-fixture');assert.equal(configs.claude.model,'sonnet');assert.equal(configs.codex.timeout_minutes,42);assert.equal(configs.claude.timeout_minutes,42);
  assert.equal(configs.codex.system_append,'Instrukcja Codex');assert.equal(configs.claude.system_append,'Instrukcja Claude Code');assert.deepEqual(errors,[]);
  console.log('local-agent-settings-smoke: OK');
 } finally {await browser.close();await server.close();}
})().catch(e=>{console.error(e);process.exit(1);});

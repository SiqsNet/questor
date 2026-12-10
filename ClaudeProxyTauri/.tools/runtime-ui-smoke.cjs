const {chromium}=require('../node_modules/playwright-core');
const {installDefaults}=require('./lib/tauri-mock.cjs');
const assert=require('node:assert/strict');
(async()=>{
 const {createServer}=await import('vite');
 const server=await createServer({server:{host:'127.0.0.1',port:0,strictPort:false},logLevel:'error'});
 await server.listen();
 const browser=await chromium.launch({executablePath:(process.env.CPT_BROWSER||'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe'),headless:true});
 try {
  const page=await browser.newPage({viewport:{width:1440,height:1100},colorScheme:'dark'});const errors=[];page.on('pageerror',error=>errors.push(error.message));
  await installDefaults(page);await page.addInitScript(()=>{
   const now=new Date().toISOString();const callbacks={};const listeners={};let counter=0;
   const settings={proxy_url:'https://example.invalid',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:true,team_mode:false,team_rounds:1,team_concurrency:2,default_working_directory:'C:/'};
   const conversation={id:'A',title:'Runtime UI fixture',updated_at:now,pinned:false,archived:false,working_directory:'C:/',mode:'chat',provider:'claude'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const first={id:'T1',parent_task_id:null,conversation_id:'A',mode:'foreground',title:'Praca w czacie',status:'running',created_at:now,updated_at:now,result:'',error:null};
   const fixture={calls:[],tasks:[first],events:[{id:1,task_id:'T1',conversation_id:'A',kind:'task.started',status:'running',timestamp_utc:now,details:{model:'fixture'}}],policy:{context_tokens:32768,output_reserve:4096,system_reserve:2048},emit:(name,payload)=>{for(const callback of listeners[name]||[])callback({event:name,id:1,payload});}};
   window.__runtimeFixture=fixture;
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:(event,id)=>{listeners[event]=(listeners[event]||[]).filter(callback=>callback!==callbacks[id]);}};
   const event=(task,kind,status)=>{const value={id:fixture.events.length+1,task_id:task.id,conversation_id:'A',kind,status,timestamp_utc:new Date().toISOString(),details:{analysis_only:true}};fixture.events.push(value);fixture.emit('task_event',value);};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations:[conversation],prompts:[],proxy_enabled:true,active_conversation_id:'A'};
    if(cmd==='list_conversations')return args.archived?[]:[conversation];
    if(cmd==='get_messages')return[{id:'M1',conversation_id:'A',role:'user',content:'Praca w toku',status:'success',created_at:now}];
    if(cmd==='usage_summary')return usage;
    if(['list_documents','jobs_list','team_runs'].includes(cmd))return[];
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_tasks')return fixture.tasks.filter(task=>!args.conversationId||task.conversation_id===args.conversationId).map(task=>({...task}));
    if(cmd==='stage_plans')return {enabled:fixture.planEnabled??false,plans:fixture.plans??[]};
    if(cmd==='set_stage_plans_enabled'){fixture.planEnabled=args.enabled;return;}
    if(cmd==='stop_stage_plan'){fixture.plans.forEach(plan=>{plan.status='stopped';plan.reason='Zatrzymano plan.';});return;}
    if(cmd==='runtime_events')return fixture.events.filter(value=>value.task_id===args.taskId&&value.id>args.afterId).slice(0,args.limit);
    if(cmd==='context_policy')return{...fixture.policy};
    if(cmd==='save_context_policy'){fixture.policy={context_tokens:args.contextTokens,output_reserve:args.outputReserve,system_reserve:2048};return{...fixture.policy};}
    if(cmd==='start_background_task'){const task={id:'T'+(fixture.tasks.length+1),parent_task_id:args.parentTaskId,conversation_id:args.conversationId,worker_conversation_id:'WORKER',mode:'background',title:args.prompt,status:'queued',created_at:now,updated_at:now,result:'',error:null};fixture.tasks.unshift(task);event(task,'task.queued','queued');return{...task};}
    if(cmd==='steer_task'){const task=fixture.tasks.find(task=>task.id===args.taskId);task.status='steering';event(task,'steering.queued','steering');return;}
    if(cmd==='cancel_background_task'){const task=fixture.tasks.find(task=>task.id===args.taskId);task.status='cancelled';event(task,'task.cancelled','cancelled');return;}
    throw Error('Unexpected fixture command: '+cmd);
   }};
  });
  await page.goto('http://127.0.0.1:'+server.httpServer.address().port);
  await page.getByRole('button',{name:/Runtime UI fixture/}).first().click();
  await page.getByRole('button',{name:'Zadania AI',exact:true}).click();
  const panel=page.getByRole('region',{name:'Zadania AI i oś czasu'});await panel.waitFor();
  await panel.getByText('Plan etapów',{exact:true}).click();
  const planToggle=panel.getByRole('checkbox',{name:'Zezwalaj na plan etapów w tej rozmowie'});await planToggle.waitFor();assert.equal(await planToggle.isChecked(),false);
  await planToggle.check();await page.waitForFunction(()=>window.__runtimeFixture.planEnabled===true);
  await page.evaluate(()=>{window.__runtimeFixture.plans=[{id:'P1',status:'active',reason:'',current_stage:0,phase:'verify',draft:{explanation:'Plan weryfikacji usługi',target:'shared_terminal',working_directory:'',stages:[{title:'Sprawdzenie usługi',command:'service-fixture',verify_command:'verify-fixture',timeout_seconds:60}]},actions:[{stage:0,phase:'action',result_id:'Rtest1',status:'success',exit_code:0},{stage:0,phase:'verify',result_id:'Rtest2',status:'pending_approval',exit_code:null}]}];});
  await panel.getByText('Plan weryfikacji usługi',{exact:true}).waitFor();assert.ok((await panel.innerText()).includes('Wynik jeszcze niepotwierdzony'));assert.ok((await panel.innerText()).includes('Rtest2'));
  await panel.getByText('Polecenia etapu',{exact:true}).click();await panel.getByText('verify-fixture',{exact:true}).waitFor();
  await page.screenshot({path:'.tools/stage-plan-ui-smoke.png',fullPage:true});
  await panel.getByRole('button',{name:'Zatrzymaj plan',exact:true}).click();await page.waitForFunction(()=>window.__runtimeFixture.plans[0].status==='stopped');
  await panel.getByRole('textbox',{name:'Zmiana kierunku zadania'}).fill('Skup się na logach.');
  await panel.getByRole('button',{name:'Przekaż zmianę',exact:true}).click();
  await page.waitForFunction(()=>window.__runtimeFixture.calls.some(call=>call.cmd==='steer_task'&&call.args.taskId==='T1'));
  await panel.getByRole('textbox',{name:'Polecenie analizy w tle'}).fill('Pierwsza analiza');await panel.getByRole('button',{name:'Uruchom w tle',exact:true}).click();
  await page.waitForFunction(()=>window.__runtimeFixture.tasks.length===2);
  await panel.getByRole('button',{name:'Podzadanie',exact:true}).click();await panel.getByRole('textbox',{name:'Polecenie analizy w tle'}).fill('Analiza dziecka');await panel.getByRole('button',{name:'Uruchom w tle',exact:true}).click();
  await page.waitForFunction(()=>window.__runtimeFixture.calls.some(call=>call.cmd==='start_background_task'&&call.args.parentTaskId==='T2'));
  await panel.getByRole('button',{name:'Zatrzymaj',exact:true}).click();await page.waitForFunction(()=>window.__runtimeFixture.tasks.find(task=>task.id==='T3').status==='cancelled');
  await panel.getByText('Budżet kontekstu i kompresja historii',{exact:true}).click();await panel.getByRole('spinbutton',{name:'Budżet kontekstu w tokenach'}).fill('65536');await panel.getByRole('button',{name:'Zapisz budżet',exact:true}).click();
  await page.waitForFunction(()=>window.__runtimeFixture.policy.context_tokens===65536);
  await page.evaluate(()=>{const task=window.__runtimeFixture.tasks.find(task=>task.id==='T3');task.status='completed';task.result='## Wynik\nGotowa analiza';window.__runtimeFixture.emit('task_event',{task_id:'T3'});});
  await panel.getByText('Gotowa analiza',{exact:true}).waitFor();
  await page.evaluate(()=>{const now=new Date().toISOString();window.__runtimeFixture.tasks.unshift({id:'OTHER',conversation_id:'B',mode:'foreground',title:'Obca rozmowa',status:'running',created_at:now,updated_at:now,result:''});});
  await panel.getByRole('checkbox',{name:'Pokaż zadania ze wszystkich rozmów',exact:true}).check();
  await panel.getByRole('button',{name:/Obca rozmowa/}).click();
  await panel.getByRole('textbox',{name:'Zmiana kierunku zadania'}).fill('Zmiana dotyczy wyłącznie rozmowy B.');
  await panel.getByRole('button',{name:'Przekaż zmianę',exact:true}).click();
  await page.waitForFunction(()=>window.__runtimeFixture.calls.some(call=>call.cmd==='steer_task'&&call.args.taskId==='OTHER'));
  assert.equal(await panel.getByRole('button',{name:'Podzadanie',exact:true}).isDisabled(),true);
  assert.deepEqual(errors,[]);
  const calls=await page.evaluate(()=>window.__runtimeFixture.calls.filter(call=>['steer_task','start_background_task','cancel_background_task','save_context_policy'].includes(call.cmd)));
  assert.equal(calls.length,6);assert.equal(calls.filter(call=>call.cmd==='start_background_task').length,2);
  await page.screenshot({path:'.tools/runtime-ui-smoke.png',fullPage:true});
  console.log(JSON.stringify({panel:true,crossConversationSteering:true,foregroundBusy:true,steering:true,background:true,child:true,cancel:true,contextPolicy:true,result:true,pageErrors:errors,calls},null,2));
 } finally {await browser.close();await server.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});

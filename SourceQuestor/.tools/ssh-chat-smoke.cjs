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
   const conversation={id:'A',title:'Runtime UI fixture',updated_at:now,pinned:false,archived:false,working_directory:'C:/',mode:'local',provider:'claude'};
   const usage={requests:0,reported_requests:0,unknown_requests:0,input_tokens:0,output_tokens:0,cache_read_tokens:0,cache_creation_tokens:0,total_tokens:0,cost_usd:0,reported_cost_requests:0};
   const first={id:'T1',parent_task_id:null,conversation_id:'A',mode:'foreground',title:'Praca w czacie',status:'running',created_at:now,updated_at:now,result:'',error:null};
   const fixture={calls:[],tasks:[first],events:[{id:1,task_id:'T1',conversation_id:'A',kind:'task.started',status:'running',timestamp_utc:now,details:{model:'fixture'}}],policy:{context_tokens:32768,output_reserve:4096,system_reserve:2048},emit:(name,payload)=>{for(const callback of listeners[name]||[])callback({event:name,id:1,payload});}};
   window.__runtimeFixture=fixture;fixture.sessions={};fixture.chats=[conversation];
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:(event,id)=>{listeners[event]=(listeners[event]||[]).filter(callback=>callback!==callbacks[id]);}};
   const event=(task,kind,status)=>{const value={id:fixture.events.length+1,task_id:task.id,conversation_id:'A',kind,status,timestamp_utc:new Date().toISOString(),details:{analysis_only:true}};fixture.events.push(value);fixture.emit('task_event',value);};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='create_conversation'){const chat={...conversation,id:'B',title:'Nowy czat SSH'};fixture.chats.push(chat);return{...chat};}
    if(cmd==='update_conversation'){Object.assign(fixture.chats.find(chat=>chat.id===args.id),args);return;}
    if(cmd==='ssh_profiles_list')return[{id:'PASS',name:'Zapisane logowanie',group:'Test',target:'host-A',password:true,password_present:true,username:'fixture',port:22,host_key:''}];if(cmd==='list_project_memory')return[];
    if(cmd==='ssh_terminal_start'){fixture.sessions[args.id]={owner:args.conversationId,output:args.output};setTimeout(()=>{args.output.onmessage({type:'ready'});args.output.onmessage({type:'output',bytes:Array.from(new TextEncoder().encode('CONNECTED '+args.target+'\r\n'))});},50);return;}
    if(cmd==='ssh_terminal_close'){fixture.sessions[args.id]?.output.onmessage({type:'exited',code:0});delete fixture.sessions[args.id];return;}
    if(cmd==='ssh_terminal_share' && fixture.failShare){fixture.failShare=false;throw Error('TEST_SHARE_FAILED');}
    if(['ssh_terminal_resize','ssh_terminal_input','ssh_terminal_share'].includes(cmd))return;

    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings,db_path:'FIXTURE.sqlite3',conversations:fixture.chats,prompts:[],proxy_enabled:true,active_conversation_id:null};
    if(cmd==='list_conversations')return args.archived?[]:fixture.chats;
    if(cmd==='get_messages')return[{id:'M1',conversation_id:'A',role:'user',content:'Praca w toku',status:'success',created_at:now}];
    if(cmd==='usage_summary')return usage;
    if(['list_documents','jobs_list','team_runs'].includes(cmd))return[];
    if(cmd==='healthcheck')return{ok:true,status_code:200,message:'Fixture',checked_at:now,duration_ms:1};
    if(cmd==='runtime_tasks')return fixture.tasks.filter(task=>!args.conversationId||task.conversation_id===args.conversationId).map(task=>({...task}));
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

  const visible=()=>page.locator('.ssh-terminal-dialog:not([hidden])');
  await page.getByRole('button',{name:/Runtime UI fixture/}).first().click();
  await page.getByRole('button',{name:'Terminal',exact:true}).click();
  await visible().getByRole('combobox',{name:'Sesja terminala',exact:true}).selectOption('profile:PASS');assert.equal(await visible().getByRole('combobox',{name:'Logowanie',exact:true}).inputValue(),'password');assert.equal(await visible().getByRole('textbox',{name:'Użytkownik SSH',exact:true}).inputValue(),'fixture');
  await visible().getByRole('button',{name:'Połącz',exact:true}).click();
  await visible().getByRole('button',{name:'Udostępnij agentowi',exact:true}).waitFor();
  await visible().getByRole('button',{name:'Udostępnij agentowi',exact:true}).click();
  await page.locator('.ssh-terminal-dialog:not([hidden])').waitFor({state:'hidden'});
  await page.waitForFunction(()=>document.activeElement?.getAttribute('aria-label')==='Wiadomość do modelu');
  await page.getByRole('button',{name:'Terminal · dla agenta',exact:true}).click();
  await visible().getByText('Udostępniono agentowi tej rozmowy. Klawiatura zablokowana.',{exact:true}).waitFor();
  await visible().getByRole('button',{name:'Przejmij klawiaturę',exact:true}).click();
  await visible().getByRole('button',{name:'Udostępnij agentowi',exact:true}).waitFor();
  await page.evaluate(()=>window.__runtimeFixture.failShare=true);
  await visible().getByRole('button',{name:'Udostępnij agentowi',exact:true}).click();
  await visible().getByText('Error: TEST_SHARE_FAILED',{exact:true}).waitFor();
  assert.equal(await visible().isVisible(),true);
  await visible().getByRole('button',{name:'Przypnij terminal z prawej',exact:true}).click();
  await visible().getByRole('button',{name:'Udostępnij agentowi',exact:true}).click();
  await visible().getByText('Udostępniono agentowi tej rozmowy. Klawiatura zablokowana.',{exact:true}).waitFor();
  assert.ok(await visible().isVisible(),'udostępnienie w docku pozostawia terminal widoczny');
  assert.ok(await visible().evaluate(el=>el.classList.contains('ssh-layout-dock')));
  // Kolejne scenariusze korzystają z pływającego okna.
  await visible().getByRole('button',{name:'Odepnij terminal',exact:true}).click();
  const startArgs=await page.evaluate(()=>window.__runtimeFixture.calls.find(call=>call.cmd==='ssh_terminal_start').args);assert.equal(startArgs.profileId,'PASS');assert.equal(startArgs.password,true);assert.equal('credential' in startArgs,false);
  const idA=await page.evaluate(()=>Object.keys(window.__runtimeFixture.sessions)[0]);
  await page.getByRole('button',{name:/Nowa rozmowa/}).first().click();
  await page.getByRole('button',{name:'Terminal',exact:true}).click();
  await visible().getByRole('textbox',{name:'Alias SSH lub użytkownik@host',exact:true}).fill('host-B');
  await visible().getByRole('button',{name:'Połącz',exact:true}).click();
  await visible().getByRole('button',{name:'Udostępnij agentowi',exact:true}).waitFor();
  await visible().getByRole('button',{name:'Udostępnij agentowi',exact:true}).click();
  await page.locator('.ssh-terminal-dialog:not([hidden])').waitFor({state:'hidden'});
  await page.waitForFunction(()=>document.activeElement?.getAttribute('aria-label')==='Wiadomość do modelu');
  await page.getByRole('button',{name:'Terminal · dla agenta',exact:true}).click();
  await visible().getByText('Udostępniono agentowi tej rozmowy. Klawiatura zablokowana.',{exact:true}).waitFor();
  await page.evaluate(()=>window.__runtimeFixture.emit('ssh_sharing_revoked',{conversation_id:'B'}));
  await visible().getByRole('button',{name:'Udostępnij agentowi',exact:true}).waitFor();
  const sessions=await page.evaluate(()=>Object.entries(window.__runtimeFixture.sessions).map(([id,session])=>({id,owner:session.owner})));
  assert.equal(sessions.length,2);assert.deepEqual(sessions.map(session=>session.owner).sort(),['A','B']);
  await page.getByRole('button',{name:/Runtime UI fixture/}).first().click();
  await page.getByRole('button',{name:'Terminal · dla agenta',exact:true}).click();
  // Połączona sesja pokazuje cel w tytule okna (formularz połączenia tylko przed połączeniem).
  assert.match(await visible().locator('.ssh-title-target').innerText(),/host-A/);
  await visible().getByRole('button',{name:'Przejmij klawiaturę',exact:true}).click();
  await visible().getByRole('button',{name:'Udostępnij agentowi',exact:true}).waitFor();
  await page.evaluate(()=>window.__runtimeFixture.sessions[Object.keys(window.__runtimeFixture.sessions).find(id=>window.__runtimeFixture.sessions[id].owner==='B')].output.onmessage({type:'output',bytes:Array.from(new TextEncoder().encode('BACKGROUND_B_ONLY'))}));
  await visible().locator('.xterm-helper-textarea').focus();await page.keyboard.type('alpha');
  await page.waitForFunction(id=>window.__runtimeFixture.calls.some(call=>call.cmd==='ssh_terminal_input'&&call.args.id===id&&call.args.data==='a'),idA);
  await visible().getByRole('button',{name:'Rozłącz',exact:true}).click();
  await page.waitForFunction(()=>Object.keys(window.__runtimeFixture.sessions).length===1);
  await page.getByRole('button',{name:/Nowy czat SSH/}).first().click();
  await page.getByRole('button',{name:'Terminal',exact:true}).click();
  assert.match(await visible().locator('.ssh-title-target').innerText(),/host-B/);
  assert.equal(await visible().getByRole('button',{name:'Rozłącz',exact:true}).isEnabled(),true);
  assert.equal(await page.evaluate(()=>window.__runtimeFixture.calls.filter(call=>call.cmd==='ssh_terminal_start').length),2);
  await page.screenshot({path:'.tools/ssh-chat-smoke.png',fullPage:true});
  assert.deepEqual(errors,[]);console.log(JSON.stringify({savedProfileAutoLogin:true,profileIdWithoutPlaintext:true,shareHidesAndFocusesChat:true,shareFailureStaysOpen:true,separateOwners:true,createsNewChat:true,restoresSession:true,shareBoundToOwner:true,revocationIsolated:true,keyboardRouting:true,closeIsolated:true,noReconnectOnSwitch:true,pageErrors:errors},null,2));
 } finally {await browser.close();await server.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});

const {installDefaults,startApp}=require('../../.tools/lib/tauri-mock.cjs');
const assert=require('node:assert/strict');
(async()=>{const app=await startApp({viewport:{width:1600,height:1000}});const {page,errors}=app;
try {await installDefaults(page);await page.addInitScript(()=>{
 const doc={id:'R1',title:'Network guide',kind:'reference',source_path:'C:/notes/network.md',enabled:true,chars:8,updated_at:new Date().toISOString(),always:false,status:'',scope:'',skill_name:'',skill_description:'',no_model:false,no_user:false,skill_dir:'',content:'ORIGINAL',revision:'rev-fixture',library_meta:{description:'Network setup',tags:['network']}};
 window.fixture={doc,calls:[]};let counter=0;
 window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
 window.__TAURI_INTERNALS__={transformCallback:()=>++counter,unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
 window.fixture.calls.push({cmd,args});
 if(cmd==='plugin:event|listen')return args.handler;if(cmd==='plugin:event|unlisten')return;
 if(cmd==='bootstrap')return{settings:{proxy_url:'https://example.invalid',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:true,default_working_directory:''},db_path:'FIXTURE',conversations:[],prompts:[],proxy_enabled:true,auto_approve_powershell:false,active_conversation_id:null};
 if(cmd==='list_documents')return[structuredClone(doc)];if(cmd==='get_document')return structuredClone(doc);
 if(cmd==='save_library_material'){Object.assign(doc,{content:args.content,library_meta:args.meta,scope:args.scope});return;}
 if(cmd==='set_document_always'){doc.always=args.always;return;}
 if(cmd==='usage_summary')return{requests:0,total_tokens:0,cost_usd:0,reported_requests:0,unknown_requests:0};
 return window.__defaultInvoke(cmd,args);
 }};
 });await page.goto(app.url);await page.getByLabel('Wiadomość do modelu').waitFor();
 await page.locator('.nav-item').filter({hasText:'Skille i referencje'}).click();
 await page.getByRole('button',{name:'Edytuj materiał',exact:true}).click();
 const editor=page.getByRole('dialog',{name:'Edytuj materiał'});await editor.waitFor();
 await editor.getByLabel('Opis zastosowania').fill('Edited description');await editor.getByLabel('Treść snapshotu').fill('EDITED');await editor.getByRole('button',{name:'Zapisz lokalną wersję'}).click();await editor.waitFor({state:'hidden'});
 const save=await page.evaluate(()=>window.fixture.calls.find(c=>c.cmd==='save_library_material').args);assert.equal(save.expectedRevision,'rev-fixture');assert.equal(save.expected,'ORIGINAL');assert.equal(save.content,'EDITED');assert.equal(save.meta.description,'Edited description');
 await page.getByLabel('Przypnij do indeksu: Network guide').click();assert.equal(await page.evaluate(()=>window.fixture.doc.always),true);
 await page.getByRole('button',{name:'Wczytaj do tej tury'}).click();assert.match(await page.getByLabel('Wiadomość do modelu').inputValue(),/^\/library R1 /);
 assert.deepEqual(errors,[]);console.log('PASS library editor, revision, pin and explicit load');
}finally{await app.close();}})().catch(e=>{console.error(e);process.exit(1);});

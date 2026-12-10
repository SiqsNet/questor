const assert=require('node:assert/strict');
const {startApp,installDefaults}=require('./lib/tauri-mock.cjs');
(async()=>{
 const app=await startApp({viewport:{width:1440,height:1100}});const {page,errors}=app;
 try {
  await installDefaults(page);
  await page.addInitScript(()=>{
   const now=new Date().toISOString();const callbacks={},listeners={};let counter=0;
   const book={version:1,enabled:true,currency:'USD',unit:'per_million_tokens',verified_on:'2026-11-23',source:'https://developers.openai.com/api/docs/pricing',default_service_tier:'default',missing_cache_policy:'conservative',rates:[{model:'gpt-6.1-sol',aliases:[],service_tiers:['default'],input_usd_per_million:2,cached_input_usd_per_million:.1,cache_write_usd_per_million:2.5,output_usd_per_million:10,max_input_tokens:1050000,long_context:{threshold_input_tokens:272000,input_multiplier:2,output_multiplier:1.5}}]};
   const initial=JSON.stringify(book,null,2);const fixture={calls:[],config:{json:initial,default_json:initial,revision:'r1'},filled:false};window.__pricingFixture=fixture;
   const usage=()=>({requests:1,reported_requests:1,unknown_requests:0,input_tokens:1000,output_tokens:100,cache_read_tokens:200,cache_creation_tokens:0,total_tokens:1100,cost_usd:fixture.filled?.0037:0,reported_cost_requests:0,estimated_cost_requests:fixture.filled?1:0,estimated_cost_usd:fixture.filled?.0037:0});
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__TAURI_INTERNALS__={transformCallback:callback=>{callbacks[++counter]=callback;return counter;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    fixture.calls.push({cmd,args});
    if(cmd==='plugin:event|listen'){(listeners[args.event]??=[]).push(callbacks[args.handler]);return args.handler;}if(cmd==='plugin:event|unlisten')return;
    if(cmd==='bootstrap')return{settings:{proxy_url:'https://example.invalid',theme:'dark',shell:'auto',timeout_seconds:60,retention_days:30,token_present:false,default_working_directory:'C:/'},db_path:'FIXTURE.sqlite3',conversations:[],prompts:[],proxy_enabled:false,active_conversation_id:null};
    if(cmd==='usage_summary')return usage();
    if(cmd==='plugins_list')return{plugins:[],theme_tokens:[]};
    if(cmd==='openai_pricing')return structuredClone(fixture.config);
    if(cmd==='save_openai_pricing'){
     if(args.revision!==fixture.config.revision)throw Error('Cennik zmienił się w innym oknie');
     let value;try{value=JSON.parse(args.json);}catch{throw Error('Niepoprawny JSON cennika');}
     if(value.rates.some(rate=>rate.input_usd_per_million<0))throw Error('Niepoprawna stawka');
     fixture.config={...fixture.config,json:JSON.stringify(value,null,2),revision:'r2'};return structuredClone(fixture.config);
    }
    if(cmd==='preview_openai_costs')return{revision:fixture.config.revision,request_ids:['legacy-1'],eligible:1,unpriced:1,estimated_usd:.0037,with_assumptions:1,limit:5000};
    if(cmd==='backfill_openai_costs'){if(args.revision!==fixture.config.revision||JSON.stringify(args.requestIds)!=='["legacy-1"]')throw Error('Niezgodny podgląd');fixture.filled=true;return{updated:1,estimated_usd:.0037};}
    if(cmd==='usage_dashboard')return{first:now.slice(0,10),days:1,rows:[{day:now.slice(0,10),provider:'openai',model:'gpt-6.1-sol',requests:1,success:1,errors:0,input:1000,output:100,tokens:1100,cacheRead:200,cacheWrite:0,cost:fixture.filled?.0037:0,costReported:0,costEstimated:fixture.filled?1:0,estimatedCost:fixture.filled?.0037:0,tokenReported:1,inputReported:1,outputReported:1,cacheReadReported:1,cacheWriteReported:1}]};
    return window.__defaultInvoke(cmd,args);
   }};
  });
  await page.goto(app.url);await page.getByRole('button',{name:'Ustawienia',exact:true}).click();
  await page.getByRole('navigation',{name:'Sekcje ustawień',exact:true}).getByRole('button',{name:'Konfiguracja AI',exact:true}).click();
  const pricing=page.getByRole('region',{name:'Cennik i koszty OpenAI',exact:true});await pricing.waitFor();
  await pricing.getByText('Edytuj cennik JSON',{exact:true}).click();const editor=pricing.getByRole('textbox',{name:'Cennik OpenAI (JSON)',exact:true});
  await editor.fill('{broken');await pricing.getByRole('button',{name:'Zapisz cennik',exact:true}).click();await pricing.getByRole('alert').filter({hasText:'Niepoprawny JSON'}).waitFor();
  const json=await page.evaluate(()=>{const value=JSON.parse(window.__pricingFixture.config.json);value.rates[0].input_usd_per_million=3;return JSON.stringify(value,null,2);});
  await editor.fill(json);await pricing.getByRole('button',{name:'Zapisz cennik',exact:true}).click();await pricing.getByRole('status').waitFor();
  assert.equal(await page.evaluate(()=>window.__pricingFixture.filled),false,'saving rates must not reprice history');
  await pricing.getByRole('button',{name:'Podgląd brakujących kosztów OpenAI',exact:true}).click();await pricing.getByRole('button',{name:'Uzupełnij koszty z podglądu',exact:true}).waitFor();
  assert.equal(await page.evaluate(()=>window.__pricingFixture.filled),false,'preview must not write costs');
  await pricing.screenshot({path:'.tools/pricing-ui-smoke.png'});
  await pricing.getByRole('button',{name:'Uzupełnij koszty z podglądu',exact:true}).click();await page.waitForFunction(()=>window.__pricingFixture.filled);
  await page.getByRole('button',{name:'Statystyki AI',exact:true}).click();await page.getByRole('heading',{name:'Statystyki AI',exact:true}).waitFor();
  const row=page.getByRole('row').filter({hasText:'gpt-6.1-sol'});await row.waitFor();assert.match(await row.innerText(),/≈/);assert.match(await row.innerText(),/0[,.]0037/);
  assert.ok((await page.locator('.usage-kpis').innerText()).includes('szacowane'));
  await page.screenshot({path:'.tools/pricing-dashboard-smoke.png',fullPage:true});assert.deepEqual(errors,[]);
  console.log(JSON.stringify({pricingEditor:true,validation:true,previewBeforeWrite:true,estimatedCostVisible:true,pageErrors:errors}));
 } catch(error) {console.error(JSON.stringify({pageErrors:errors}));await page.screenshot({path:'.tools/pricing-ui-failure.png',fullPage:true});throw error;}
 finally {await app.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});

// Wspólne wyposażenie skryptów smoke UI (atrapa backendu Tauri w przeglądarce).
//
// Problem, który to rozwiązuje: każdy skrypt miał własną atrapę `__TAURI_INTERNALS__.invoke`, a nieznane komendy zwracały `null`.
// Gdy frontend dostał nową komendę zwracającą tablicę (np. `task_lessons_pending`), komponent robił `list.length` na `null`,
// strona się wywalała i 14 skryptów padało naraz. Teraz domyślna odpowiedź dla komendy jest wyliczana z kodu frontendu:
// `invoke<TYP[]>('komenda')` → `[]`, `invoke<Record<…>>` → `{}`, reszta → `null`. Nowa komenda dostaje poprawny kształt bez ręcznej pracy.
//
// Użycie w skrypcie smoke:
//   const {installDefaults, startApp}=require('./lib/tauri-mock.cjs');
//   await installDefaults(page);              // PRZED własnym page.addInitScript
//   …w atrapie na końcu:  return window.__defaultInvoke(cmd,args);   // zamiast `return null;`
//   Nieobsłużone komendy: `await page.evaluate(()=>window.__unmocked)`.
//   startApp({viewport}) uruchamia serwer Vite i przeglądarkę (CPT_BROWSER albo Edge z Windows) i zwraca {page,errors,url,close}.
const fs=require('node:fs');
const path=require('node:path');
const SRC=path.join(__dirname,'..','..','src');

function sourceFiles(dir){
  return fs.readdirSync(dir,{withFileTypes:true}).flatMap(entry=>{
    const full=path.join(dir,entry.name);
    if(entry.isDirectory()) return entry.name==='i18n'?[]:sourceFiles(full);
    return /\.(ts|tsx)$/.test(entry.name)&&!entry.name.endsWith('.d.ts')?[full]:[];
  });
}

/** Typ z `invoke<TYP>(` z poprawnym dopasowaniem zagnieżdżonych nawiasów ostrych. */
function* invokeCalls(text){
  const start=/invoke<|invoke\(/g;
  let match;
  while((match=start.exec(text))){
    let index=match.index+match[0].length;
    let type=null;
    if(match[0]==='invoke<'){
      let depth=1;const begin=index;
      while(index<text.length&&depth>0){const c=text[index++];if(c==='<')depth++;else if(c==='>'&&text[index-2]!=='=')depth--;}
      type=text.slice(begin,index-1).trim();
      if(text[index]!=='(') continue;
      index++;
    }
    const name=/^\s*['"]([a-z0-9_]+)['"]/.exec(text.slice(index,index+80));
    if(name) yield {name:name[1],type};
  }
}

/** Domyślne odpowiedzi komend wyliczone z kodu frontendu. */
function commandDefaults(){
  const defaults={};
  for(const file of sourceFiles(SRC)){
    for(const {name,type} of invokeCalls(fs.readFileSync(file,'utf8'))){
      let value=null;
      if(type){
        if(/\[\]$/.test(type)||/^(Readonly)?Array</.test(type)) value=[];
        else if(/^(Partial<)?Record</.test(type)) value={};
      }
      // Ten sam komunikat może być wołany z kilku miejsc; tablica wygrywa z null, bo brak tablicy wywala komponenty.
      if(!(name in defaults)||(Array.isArray(value)&&!Array.isArray(defaults[name]))) defaults[name]=value;
    }
  }
  return defaults;
}

async function installDefaults(page){
  await page.addInitScript(({defaults})=>{
    window.__unmocked=[];
    window.__defaultInvoke=cmd=>{
      if(Object.prototype.hasOwnProperty.call(defaults,cmd)) return JSON.parse(JSON.stringify(defaults[cmd]));
      window.__unmocked.push(cmd);
      return null;
    };
  },{defaults:commandDefaults()});
}

async function startApp({viewport={width:1280,height:900}}={}){
  const {chromium}=require('../../node_modules/playwright-core');
  const {createServer}=await import('vite');
  const executablePath=process.env.CPT_BROWSER||'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe';
  const server=await createServer({server:{host:'127.0.0.1',port:0,strictPort:false},logLevel:'error'});
  await server.listen();
  const browser=await chromium.launch({executablePath,headless:true});
  const page=await browser.newPage({viewport});
  const errors=[];
  page.on('pageerror',error=>errors.push(error.message));
  return {page,errors,browser,server,url:'http://127.0.0.1:'+server.httpServer.address().port,
    close:async()=>{await browser.close();await server.close();}};
}

module.exports={commandDefaults,installDefaults,startApp};

if(require.main===module){
  const defaults=commandDefaults();
  const arrays=Object.entries(defaults).filter(([,v])=>Array.isArray(v)).length;
  console.log(`tauri-mock: ${Object.keys(defaults).length} komend, w tym ${arrays} zwracających tablicę`);
  // Komendy, których brak tablicy wywołał awarię w 14 skryptach, muszą mieć tablicę.
  for(const name of ['task_lessons_pending','list_documents','jobs_list','memory_list','list_conversations','runtime_tasks']){
    if(!Array.isArray(defaults[name])){console.error('BRAK domyślnej tablicy dla',name);process.exit(1);}
  }
}

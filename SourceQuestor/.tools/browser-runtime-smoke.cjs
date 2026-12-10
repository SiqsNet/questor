// Test integracyjny modułu przeglądarki (browser-runtime/browser.cjs) na prawdziwym Edge/Chrome bez okna (QUAESTOR_BROWSER_HEADLESS=1) i lokalnej stronie
// testowej: formularz logowania, shadow DOM, ramka z tej samej domeny, konsola, okno dialogowe, przebudowa DOM, nawigacja poza domenę.
// Sprawdza nowe akcje (type, press, scroll, goto, wait, read_html, console), odczyt (rodzaje i wartości pól, ramki, shadow DOM) i odporność.
// Linux: node .tools/browser-runtime-smoke.cjs (z kopii z linuksowym node_modules; wymaga Edge albo Chrome).
const http=require('node:http');const {spawn}=require('node:child_process');const path=require('node:path');const fs=require('node:fs');const os=require('node:os');
const assert=require('node:assert/strict');
const PAGE=`<!doctype html><meta charset=utf-8><title>Zabbix test</title><body><h1>Panel testowy</h1>
<form id=f action="/login" method="get"><label for=u>Login</label><input id=u name=username><label for=p>Hasło</label><input id=p name=password type=password>
<label for=r>Rola</label><select id=r name=role><option>Użytkownik</option><option>Admin</option></select><label><input type=checkbox id=c name=remember> Zapamiętaj</label>
<input type=hidden name=csrf value=SEKRET_CSRF_123><input type=submit value="Zaloguj"></form>
<div id=shadow></div><iframe src="/frame" title=ramka></iframe><button id=alertbtn onclick="alert('uwaga z testu')">Pokaż alert</button>
<div id=box><button id=save onclick="document.title='Zapisano'">Zapisz</button></div><div style="height:3000px">długa strona</div><p id=bottom>Dół strony</p>
<script>console.log('start strony');console.error('BLAD_KONSOLI_42');
const sr=document.getElementById('shadow').attachShadow({mode:'open'});sr.innerHTML='<p>Tekst w shadow DOM</p>';
setTimeout(()=>{document.body.insertAdjacentHTML('afterbegin','<p id=late>Późny element</p>');const box=document.getElementById('box');box.innerHTML=box.innerHTML;},800);</script>`;
const server=http.createServer((req,res)=>{
  const url=new URL(req.url,'http://x');res.setHeader('content-type','text/html; charset=utf-8');
  if(url.pathname==='/frame')return res.end('<!doctype html><meta charset=utf-8><p>Tekst z ramki testowej</p>');
  if(url.pathname==='/login')return res.end(`<!doctype html><meta charset=utf-8><title>Po logowaniu</title><p>Zalogowano: ${url.searchParams.get('username')} jako ${url.searchParams.get('role')}; hasło: ${url.searchParams.get('password')==='TAJNE-HASLO-9'?'poprawne':'inne'}</p>`);
  res.end(PAGE);
});
(async()=>{
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  const base='http://127.0.0.1:'+server.address().port;
  const profile=fs.mkdtempSync(path.join(os.tmpdir(),'cpt-browser-'));
  const child=spawn(process.execPath,[path.join(__dirname,'..','browser-runtime','browser.cjs'),profile],{stdio:['pipe','pipe','inherit'],env:{...process.env,QUAESTOR_BROWSER_HEADLESS:'1'}});
  const lines=[];let waiting=null;let buffer='';
  child.stdout.on('data',chunk=>{buffer+=chunk;let i;while((i=buffer.indexOf('\n'))>=0){const line=buffer.slice(0,i);buffer=buffer.slice(i+1);if(waiting){const w=waiting;waiting=null;w(JSON.parse(line));}else lines.push(JSON.parse(line));}});
  const send=message=>new Promise(resolve=>{waiting=resolve;child.stdin.write(JSON.stringify(message)+'\n');});
  const ok=async message=>{const reply=await send(message);assert.equal(reply.ok,true,JSON.stringify(message)+' → '+JSON.stringify(reply));return reply.result;};
  const fails=async(message,pattern)=>{const reply=await send(message);assert.equal(reply.ok,false,'powinno się nie udać: '+JSON.stringify(message));assert.match(reply.error,pattern);};
  try {
    const token='tok-1';
    await ok({action:'open',url:base+'/'});
    await ok({action:'share',token});
    await new Promise(resolve=>setTimeout(resolve,1200));
    // Odczyt: tekst z shadow DOM i ramki, rodzaje i wartości pól.
    let snapshot=await ok({action:'read',token});
    assert.match(snapshot.text,/Tekst w shadow DOM/);assert.match(snapshot.text,/Tekst z ramki testowej/);assert.match(snapshot.text,/Późny element/);
    const by=(label,kind)=>snapshot.elements.find(e=>e.label===label&&(!kind||e.kind===kind));
    const login=by('Login','input'),password=by('Hasło','password'),role=by('Rola','select'),remember=by('Zapamiętaj','checkbox'),submit=by('Zaloguj','button');
    assert.ok(login&&password&&role&&remember&&submit,'rodzaje pól: '+JSON.stringify(snapshot.elements.map(e=>[e.label,e.kind])));
    assert.equal(password.value,null,'wartość pola hasła nie jest pokazywana');assert.equal(remember.value,'niezaznaczone');
    assert.ok(!JSON.stringify(snapshot).includes('SEKRET_CSRF_123'),'ukryte pole z tokenem nie wycieka');
    // Wpisywanie: zwykłe pole i lista tak, hasło nie, przycisk nie.
    await ok({action:'act',token,kind:'type',id:login.id,text:'admin'});
    await ok({action:'act',token,kind:'type',id:role.id,text:'Admin'});
    await fails({action:'act',token,kind:'type',id:password.id,text:'tajne'},/pole hasła/);
    await fails({action:'act',token,kind:'type',id:submit.id,text:'x'},/użyj kliknięcia/i);
    // Sejf poświadczeń: do pola hasła wolno wpisać tylko wartość oznaczoną przez hosta (`secret`), a wpisane sekrety nie wracają w odczycie pól.
    await ok({action:'act',token,kind:'type',id:password.id,text:'TAJNE-HASLO-9',secret:true});
    await ok({action:'act',token,kind:'type',id:login.id,text:'sekret-1234',secret:true});
    snapshot=await ok({action:'read',token});
    assert.equal(snapshot.elements.find(e=>e.label==='Login').value,'[z sejfu]','wartość z sejfu ukryta w odczycie pola');
    assert.ok(!JSON.stringify(snapshot).includes('TAJNE-HASLO-9')&&!JSON.stringify(snapshot).includes('sekret-1234'));
    await ok({action:'act',token,kind:'type',id:snapshot.elements.find(e=>e.label==='Login').id,text:'admin'});
    snapshot=await ok({action:'read',token});
    assert.equal(snapshot.elements.find(e=>e.label==='Login').value,'admin');assert.equal(snapshot.elements.find(e=>e.label==='Rola').value,'Admin');
    // Przebudowa DOM po odczycie: element jest odnajdywany po ścieżce.
    const save=snapshot.elements.find(e=>e.label==='Zapisz');
    await ok({action:'act',token,kind:'wait',amount:1500,text:'Późny element'});
    await ok({action:'click',token,id:save.id});
    assert.equal((await ok({action:'read',token})).title,'Zapisano');
    // Okno dialogowe nie zawiesza karty, a konsola je notuje.
    snapshot=await ok({action:'read',token});
    await ok({action:'click',token,id:snapshot.elements.find(e=>e.label==='Pokaż alert').id});
    const consoleText=(await ok({action:'act',token,kind:'console'})).message;
    assert.match(consoleText,/BLAD_KONSOLI_42/);assert.match(consoleText,/\[dialog\] alert: uwaga z testu/);
    // Odczyt HTML bez sekretów i bez skryptów.
    const html=(await ok({action:'act',token,kind:'read_html',selector:'#f'})).message;
    assert.match(html,/name="username"/);assert.ok(!html.includes('SEKRET_CSRF_123')&&!html.includes('<script'),html);
    await fails({action:'act',token,kind:'read_html',selector:'#nie-ma'},/Nie znaleziono/);
    // Przewijanie i oczekiwanie na element.
    await ok({action:'act',token,kind:'scroll',text:'bottom'});
    await ok({action:'act',token,kind:'wait',selector:'#bottom'});
    await fails({action:'act',token,kind:'wait',selector:'#nie-ma',amount:700},/nie pojawił się/);
    // Nawigacja: poza domeną odrzucona, w obrębie domeny działa; stare elementy wygasają.
    await fails({action:'act',token,kind:'goto',url:'http://example.invalid/'},/poza udostępnioną domeną/);
    snapshot=await ok({action:'read',token});
    const loginNow=snapshot.elements.find(e=>e.label==='Login');
    await ok({action:'act',token,kind:'press',key:'Enter',id:loginNow.id});
    await new Promise(resolve=>setTimeout(resolve,400));
    snapshot=await ok({action:'read',token});
    assert.match(snapshot.text,/Zalogowano: admin jako Admin; hasło: poprawne/,'hasło z sejfu dotarło do serwera: '+snapshot.text);
    await fails({action:'act',token,kind:'type',id:loginNow.id,text:'x'},/wygasł/);
    await fails({action:'act',token,kind:'press',key:'Control+Alt+Delete'},/Niedozwolony klawisz/);
    await ok({action:'act',token,kind:'goto',url:base+'/'});
    await fails({action:'act',token:'zly-token',kind:'console'},/nie jest już udostępniona/);
    console.log('browser-runtime-smoke: OK');
  } finally { child.stdin.write('{"action":"close"}\n');setTimeout(()=>child.kill(),2000);server.close();fs.rmSync(profile,{recursive:true,force:true}); }
})().catch(error=>{console.error(error);process.exitCode=1;setTimeout(()=>process.exit(1),500);});

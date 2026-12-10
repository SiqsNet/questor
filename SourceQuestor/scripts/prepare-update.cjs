// Podpisany kanał aktualizacji portable. Nie wysyła plików do sieci.
// node scripts/prepare-update.cjs --release ../Wydanie --out ../Aktualizacje-WWW/questor [--notes notes.txt]
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),cp=require('node:child_process');
const args=process.argv.slice(2);
const value=(name,fallback)=>{const i=args.indexOf(name);return i>=0?args[i+1]:fallback};
const release=path.resolve(value('--release',path.join(__dirname,'../../Wydanie')));
const out=path.resolve(value('--out',path.join(__dirname,'../../Aktualizacje-WWW/questor')));
const keyFile=path.resolve(value('--key',path.join(process.env.LOCALAPPDATA||'', 'QuaestorPublisher/update-signing-key.pem')));
if(!process.env.LOCALAPPDATA&&!args.includes('--key'))throw Error('Podaj --key z prywatnym kluczem wydawcy');
if(keyFile===out||keyFile.startsWith(out+path.sep)||keyFile===release||keyFile.startsWith(release+path.sep)||out===release||out.startsWith(release+path.sep))throw Error('Klucz oraz katalog publikacji muszą być poza Wydanie i poza sobą');
const executable=path.join(release,'Quaestor.exe');
const info=JSON.parse(cp.execFileSync(executable,['--update-info'],{encoding:'utf8',windowsHide:true,timeout:15000,maxBuffer:65536}));
if(!/^[0-9A-Za-z.+-]{1,100}$/.test(info.release)||info.release!==info.version+'+'+info.build||!Number.isSafeInteger(info.build)||info.build<=0||info.platform!=='windows-x86_64')throw Error('Nieprawidłowe metadane wydania');
const privateKey=crypto.createPrivateKey(fs.readFileSync(keyFile));
const publicKey=crypto.createPublicKey(privateKey).export({type:'spki',format:'der'}).subarray(-32).toString('base64');
const expectedKey=fs.readFileSync(path.join(__dirname,'../src-tauri/update-public-key.txt'),'utf8').trim();
if(publicKey!==expectedKey)throw Error('Prywatny klucz nie odpowiada kluczowi zaufanemu przez aplikację');
const digest=p=>crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex');
function walk(dir){return fs.readdirSync(dir,{withFileTypes:true}).sort((a,b)=>a.name.localeCompare(b.name,'en')).flatMap(e=>{
 const full=path.join(dir,e.name);if(e.isSymbolicLink())throw Error('Dowiązanie w wydaniu: '+full);
 return e.isDirectory()?walk(full):[full];
});}
const paths=['Quaestor.exe','README.md','browser-runtime','docs'].flatMap(name=>{
 const full=path.join(release,name);if(!fs.existsSync(full))throw Error('Brak '+name);return fs.statSync(full).isDirectory()?walk(full):[full];
});
const files=paths.map(full=>{
 const rel=path.relative(release,full).split(path.sep).join('/');
 if(!rel.split('/').every(s=>s&&s!=='.'&&s!=='..'&&/^[A-Za-z0-9._@+-]+$/.test(s)&&!s.endsWith('.')))throw Error('Niedozwolona nazwa: '+rel);
 const size=fs.statSync(full).size;if(size>512*1024*1024)throw Error('Plik ponad limit: '+rel);
 if(/\.(?:pem|key|pfx|p12|sqlite3?|db|dpapi|log)$/i.test(rel)||path.basename(rel).startsWith('.env'))throw Error('Prywatny plik w wydaniu: '+rel);
 return{path:rel,size,sha256:digest(full),url:'files/'+info.release+'/'+rel};
}).sort((a,b)=>a.path.localeCompare(b.path,'en'));
const notes=args.includes('--notes')?fs.readFileSync(value('--notes'),'utf8'):'Nowe wydanie Quaestor. Zmiany opisane w dokumentacji dołączonej do wydania.';
if(notes.length>16000)throw Error('Opis zmian ponad limit');
const catalog={format:1,release:info.release,version:info.version,build:info.build,platform:info.platform,schema:info.schema,notes,files};
const raw=Buffer.from(JSON.stringify(catalog,null,2)+'\n');
if(raw.length>2*1024*1024||files.length>10000||files.reduce((n,f)=>n+f.size,0)>2*1024*1024*1024)throw Error('Wydanie ponad limit');
fs.mkdirSync(out,{recursive:true});
for(const file of files){
 const target=path.join(out,...file.url.split('/'));
 if(fs.existsSync(target)&&digest(target)!==file.sha256)throw Error('Ten identyfikator kompilacji ma już inne pliki. Zbuduj z nowym QUAESTOR_BUILD_ID.');
 fs.mkdirSync(path.dirname(target),{recursive:true});if(!fs.existsSync(target))fs.copyFileSync(path.join(release,...file.path.split('/')),target);
 if(digest(target)!==file.sha256)throw Error('Niezgodna kopia: '+file.path);
}
const signature=crypto.sign(null,raw,privateKey).toString('base64');
const der=Buffer.concat([Buffer.from('302a300506032b6570032100','hex'),Buffer.from(publicKey,'base64')]);
if(!crypto.verify(null,raw,crypto.createPublicKey({key:der,format:'der',type:'spki'}),Buffer.from(signature,'base64')))throw Error('Autoweryfikacja podpisu nie przeszła');
fs.writeFileSync(path.join(out,'update.json'),raw);
fs.writeFileSync(path.join(out,'update.sig'),signature+'\n');
// Ostatni plik zmieniany na serwerze: wcześniej należy wysłać payload, manifest i podpis.
fs.writeFileSync(path.join(out,'version.txt'),info.release+'\n');
console.log(JSON.stringify({release:info.release,files:files.length,bytes:files.reduce((n,f)=>n+f.size,0),out,signature_verified:true},null,2));

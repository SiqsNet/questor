// Rzeczywisty App Server: walidacja konfiguracji i inicjalizacji MCP, bez turn/start i bez modelu.
const {spawn,spawnSync}=require('node:child_process');
const path=require('node:path');
const readline=require('node:readline');
const binary=process.env.CPT_CODEX_TEST_BINARY;
if(!binary)throw Error('Podaj CPT_CODEX_TEST_BINARY');
const allowed=['PATH','LANG','USERPROFILE','HOMEDRIVE','HOMEPATH','APPDATA','LOCALAPPDATA','ProgramData','ProgramFiles','ProgramFiles(x86)','SystemRoot','SystemDrive','WINDIR','COMSPEC','PATHEXT','TEMP','TMP','USERNAME','USERDOMAIN','OS','NUMBER_OF_PROCESSORS','PROCESSOR_ARCHITECTURE','CODEX_HOME','HOME','HTTP_PROXY','HTTPS_PROXY','NO_PROXY'];
const env=Object.fromEntries(allowed.filter(k=>process.env[k]).map(k=>[k,process.env[k]]));
const child=spawn(binary,['app-server','--listen','stdio://'],{env,windowsHide:true,stdio:['pipe','pipe','pipe']});
let done=false;
const finish=(error)=>{if(done)return;done=true;clearTimeout(timer);if(process.platform==='win32')spawnSync('taskkill.exe',['/T','/F','/PID',String(child.pid)],{windowsHide:true,stdio:'ignore'});else child.kill();if(error){console.error(error);process.exitCode=1;}else console.log('codex-start-check: OK (bez promptu modelu)');};
child.stderr.on('data',()=>{});
child.on('error',e=>finish(e.message));
child.on('exit',code=>{if(!done)finish('App Server zakończył się przed wynikiem: '+code);});
const send=value=>child.stdin.write(JSON.stringify(value)+'\n');
const timer=setTimeout(()=>finish('Brak odpowiedzi thread/start w 40 s'),40000);
readline.createInterface({input:child.stdout}).on('line',line=>{
 let v;try{v=JSON.parse(line);}catch{return;}
 if(v.id===1){if(v.error)return finish('Błąd initialize: '+JSON.stringify(v.error));send({method:'initialized'});send({id:2,method:'thread/start',params:{cwd:process.cwd(),ephemeral:true,approvalPolicy:'untrusted',approvalsReviewer:'user',sandbox:'workspace-write',developerInstructions:'OAIT: test konfiguracji bez wykonywania zadań.',config:{mcp_servers:{claudeproxytauri:{command:path.resolve('../Wydanie/ClaudeProxyTauri.exe'),args:['--mcp','--permission-task','oait-validation-only']}},sandbox_workspace_write:{writable_roots:[]}}}});}
 if(v.id===2){if(v.error)return finish('Błąd thread/start: '+JSON.stringify(v.error));if(!v.result?.thread?.id)return finish('Brak identyfikatora sesji');console.log(JSON.stringify({threadStarted:true,model:v.result.model,approvalPolicy:v.result.approvalPolicy}));finish();}
});
send({id:1,method:'initialize',params:{clientInfo:{name:'oait',version:'0.5.1'}}});

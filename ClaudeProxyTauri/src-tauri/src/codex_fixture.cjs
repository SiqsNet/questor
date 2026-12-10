// Deterministyczny App Server do testów; nigdy nie uruchamia modelu ani poleceń.
const fs = require('node:fs');
const readline = require('node:readline');
const path = require('node:path');
const send = value => process.stdout.write(JSON.stringify(value) + '\n');
let prompt = '';
const item = { type: 'commandExecution', id: 'item-fixture', command: 'echo fixture', status: 'inProgress' };
function finish(decision) {
  send({method:'item/completed', params:{item:{...item, status:decision === 'accept' ? 'completed':'declined', aggregatedOutput:'fixture output',exitCode:decision === 'accept' ? 0:1}}});
  send({method:'item/completed',params:{item:{type:'agentMessage',id:'answer',text:decision === 'accept'?'Gotowe fixture':'Odrzucone fixture'}}});
  send({method:'thread/tokenUsage/updated',params:{tokenUsage:{last:{inputTokens:12,outputTokens:3,totalTokens:15,cachedInputTokens:0}}}});
  send({method:'turn/completed',params:{turn:{id:'turn-fixture',status:'completed'}}});
}
readline.createInterface({input:process.stdin}).on('line', line => {
  const v=JSON.parse(line);fs.appendFileSync(path.join(__dirname,'calls.jsonl'),line+'\n');
  if(v.method==='initialize') send({id:v.id,result:{userAgent:'fixture'}});
  else if(v.method==='account/read') send({id:v.id,result:{account:{type:'chatgpt'},requiresOpenaiAuth:true}});
  else if(v.method==='thread/start'||v.method==='thread/resume') send({id:v.id,result:{thread:{id:'cx-fixture'}}});
  else if(v.method==='turn/start') {
    prompt=v.params.input[0].text;
    send({id:v.id,result:{turn:{id:'turn-fixture',status:'inProgress'}}});
    if(prompt.includes('QUESTION')) send({id:'question-fixture',method:'item/tool/requestUserInput',params:{threadId:'cx-fixture',turnId:'turn-fixture',itemId:'Q',questions:[{id:'choice',question:'Co wybrać?',options:[{label:'Opcja A',description:'Pierwsza'}]}]}});
    else {send({method:'item/started',params:{item}});
    send({id:'approval-fixture',method:'item/commandExecution/requestApproval',params:{threadId:'cx-fixture',turnId:'turn-fixture',itemId:item.id,command:item.command}});}
  } else if(v.method==='turn/steer') send({id:v.id,result:{turnId:'turn-fixture'}});
  else if(v.method==='turn/interrupt') {send({id:v.id,result:{}});send({method:'turn/completed',params:{turn:{id:'turn-fixture',status:'interrupted'}}});}
  else if(v.id==='approval-fixture' && !prompt.includes('HOLD')) finish(v.result.decision);
  else if(v.id==='question-fixture') {if(v.result.answers.choice.answers[0]!=='Opcja A')process.exit(2);finish('accept');}
});

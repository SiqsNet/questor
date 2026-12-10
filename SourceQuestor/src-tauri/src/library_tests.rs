use crate::{store::{AppState, id, now}, knowledge, skills};
use rusqlite::params;
use serde_json::{json, Value};

fn fixture() -> (tempfile::TempDir, AppState, String) {
    let dir=tempfile::tempdir().unwrap();
    let state=AppState::open(&dir.path().join("library.sqlite3")).unwrap();
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    (dir,state,conv)
}
fn material(state:&AppState, kind:&str, name:&str, content:&str, scope:&str, enabled:bool) -> String {
    let id=id();
    state.with_db(|db| {
        db.execute("INSERT INTO knowledge_documents(id,title,kind,source_path,content,enabled,updated_at,scope,always) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,1)",
            params![id,name,kind,format!("C:/library/{name}/{}",if kind=="skill"{"SKILL.md"}else{"note.md"}),content,enabled,now(),scope])?;
        skills::sync(db)
    }).unwrap();id
}

#[test]
fn pinned_user_only_skill_is_never_exposed_in_model_index() {
    let (_dir,state,_) = fixture();
    let secret=material(&state,"skill","manual-review","---\nname: manual-review\ndescription: review\ndisable-model-invocation: true\n---\nUSER_ONLY_BODY","",true);
    let index=knowledge::build_scoped_mode(&state,"review",Some(""),true).unwrap();
    assert!(!index.to_string().contains(&secret),"Pin must not override disable-model-invocation");
}

#[test]
fn pinned_entry_is_not_loaded_content() {
    let (_dir,state,_) = fixture();
    let doc=material(&state,"skill","review","---\nname: review\ndescription: review\n---\nBODY_NOT_IN_INDEX","",true);
    let index=knowledge::build_scoped_mode(&state,"review",Some(""),true).unwrap();
    assert_eq!(index["sources"][0]["id"],doc);
    assert_eq!(index["sources"][0]["index_only"],true);
    assert!(!index["text"].as_str().unwrap().contains("BODY_NOT_IN_INDEX"));
}

#[test]
fn skill_read_respects_conversation_scope() {
    let (_dir,state,conv)=fixture();
    material(&state,"skill","foreign","---\nname: foreign\n---\nFOREIGN_PRIVATE","C:/other-project",true);
    assert!(skills::load_skill(&state,"foreign",&conv).is_err(),"Known skill name cannot bypass scope");
}

#[tokio::test]
async fn reimport_during_paging_returns_revision_changed() {
    let (_dir,state,conv)=fixture();let state=std::sync::Arc::new(state);
    let doc=material(&state,"reference","reference","old body","",true);
    let first=knowledge::read_reference(&state,&conv,&doc,0).unwrap();
    assert!(first["revision"].as_str().is_some(),"Every delivered fragment needs a revision");
    state.with_db(|db|db.execute("UPDATE knowledge_documents SET content='new body' WHERE id=?1",[&doc])).unwrap();
    let request=json!({"kind":"read_reference","id":doc,"offset":0,"revision":first["revision"]});
    let result=crate::diagnostics::run(state,request.to_string(),Default::default(),conv).await;
    assert!(result.is_err_and(|e|e.contains("revision_changed")),"Do not silently splice a new revision");
}

#[test]
fn native_agents_are_offered_the_same_library_operations() {
    let specs=crate::claude_code_tools::specs();
    for name in ["search_library","load_skill","read_skill_file","read_reference"] {
        assert!(specs.iter().any(|s|s["name"]==name),"Missing MCP operation {name}");
    }
}

#[test]
fn read_only_session_rejects_execution_and_bounds_reads() {
 let (_dir,state,conv)=fixture();let mut session=crate::library::ReadSession::new();
 assert!(session.consume(&state,&conv,"openai",r#"{"library_request":{"kind":"powershell","command":"whoami"}}"#).is_err());
 for _ in 0..8 {assert!(session.consume(&state,&conv,"openai",r#"{"library_request":{"kind":"search_library","query":"*"}}"#).unwrap().is_none());}
 assert!(session.consume(&state,&conv,"openai",r#"{"library_request":{"kind":"search_library","query":"*"}}"#).unwrap_err().contains("LIBRARY_READ_LIMIT"));
 assert_eq!(session.consume(&state,&conv,"openai","final answer").unwrap(),Some("final answer".into()));
}
#[test]
fn read_only_schema_has_exactly_the_four_library_operations() {
 let schema=crate::library::response_schema();
 let ops=schema["properties"]["proposal"]["anyOf"][1]["properties"]["operation"]["anyOf"].as_array().unwrap();
 assert_eq!(ops.len(),4);
 assert!(!schema.to_string().contains("powershell"));
}

#[test]
fn metadata_edits_survive_sync_and_reimport_requires_resolution() {
 let (dir,state,conv)=fixture();let file=dir.path().join("note.md");std::fs::write(&file,"original").unwrap();
 knowledge::import_paths(&state,vec![file.to_string_lossy().into()],"reference".into()).unwrap();
 let docs=knowledge::list(&state).unwrap();let doc=docs.as_array().unwrap().iter().find(|d|d["builtin"]!=true).unwrap();let id=doc["id"].as_str().unwrap();
 crate::library_metadata::save(&state,id,json!({"description":"local description","tags":["test"]}),"",Some("edited"),"original",None).unwrap();
 std::fs::write(&file,"upstream").unwrap();let imported=knowledge::import_paths(&state,vec![file.to_string_lossy().into()],"reference".into()).unwrap();
 assert_eq!(imported["conflicts"].as_array().unwrap().len(),1);assert_eq!(knowledge::get(&state,id).unwrap()["content"],"edited");
 state.with_db(skills::sync).unwrap();
 assert_eq!(knowledge::get(&state,id).unwrap()["library_meta"]["description"],"local description");
 let _=conv;
}

#[test]
fn explicit_invocation_obeys_scope_and_records_revision() {
 let (_dir,state,conv)=fixture();material(&state,"skill","review","---\nname: review\n---\nReview $ARGUMENTS","",true);
 let result=crate::library::invoke(&state,&conv,"/review main.rs").unwrap().unwrap();assert!(result.contains("main.rs")&&result.contains("revision="));
 material(&state,"skill","foreign","---\nname: foreign\n---\nPRIVATE","C:/elsewhere",true);
 assert!(crate::library::invoke(&state,&conv,"/foreign").is_err());
}

#[tokio::test]
async fn http_chat_reads_material_before_final_for_both_providers() {
 use crate::{openrouter::{self,Provider},test_http::{Fixture,Reply}};use std::sync::{Arc,atomic::AtomicBool};
 for provider in [Provider::OpenAi,Provider::OpenRouter] {
  let (_dir,state,conv)=fixture();let id=material(&state,"reference","network","BODY_SENTINEL","",true);
  state.append(&conv,"user","network question","success").unwrap();openrouter::save(&state,provider,"vendor/fixture-model","sk-fixture",false).unwrap();
  let mut call=openrouter::tests::native_reply(provider,json!({"explanation":"Read reference","operation":{"kind":"read_reference","id":id,"offset":0}}));
  if provider==Provider::OpenAi {call["output"][0]["name"]=json!("cpt_diagnostics");}else{call["choices"][0]["message"]["tool_calls"][0]["function"]["name"]=json!("cpt_diagnostics");}
  let final_reply=if provider==Provider::OpenAi {json!({"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"FINAL"}]}]})}else{json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"FINAL"}}]})};
  let fixture=Fixture::start(vec![Reply::json(call),Reply::json(final_reply)]).await;
  openrouter::complete_at(&state,&conv,provider,Arc::new(AtomicBool::new(false)),&fixture.base,None).await.unwrap();
  let requests=fixture.requests.lock().unwrap();assert_eq!(requests.len(),2);assert!(!requests[0].to_string().contains("BODY_SENTINEL"));assert!(requests[1].to_string().contains("BODY_SENTINEL"));drop(requests);
  assert_eq!(knowledge::usage(&state,&conv).unwrap().as_array().unwrap().iter().filter(|r|r["path"]=="read_reference").count(),1);
  fixture.finish().await;
 }
}

#[test]
fn twelve_library_scenarios() {
 use crate::library::{self,LibraryAccess,LibraryRequest};
 let cases:Vec<Value>=serde_json::from_str(include_str!("../../tests/library/scenarios.json")).unwrap();assert_eq!(cases.len(),12);
 for case in cases {
  let (dir,state,conv)=fixture();let project=crate::core::normalize_directory(&dir.path().to_string_lossy()).unwrap();
  state.with_db(|db|db.execute("UPDATE conversations SET working_directory=?2 WHERE id=?1",params![conv,project])).unwrap();
  let body=if case["unicode"]==true {"Zażółć \"gęślą\"\n".repeat(9000)}else{"BODY_SENTINEL".into()};
  let content=format!("---\nname: procedure\ndescription: procedure\ndisable-model-invocation: {}\nuser-invocable: {}\n---\n{body}",case["no_model"]==true,case["no_user"]!=true);
  let scope=match case["scope"].as_str().unwrap(){"project"=>project.as_str(),"foreign"=>"C:/other",_=>""};
  material(&state,"skill","procedure",&content,scope,case["enabled"]==true);
  if case["companion"]==true {state.with_db(|db|{db.execute("INSERT INTO knowledge_documents(id,title,kind,source_path,content,enabled,updated_at) VALUES('companion','Companion','reference','C:/library/procedure/notes.md','COMPANION',0,'x')",[])?;skills::sync(db)}).unwrap();}
  if case["index"]==true {let index=knowledge::build_scoped_mode(&state,"procedure",Some(&project),true).unwrap();assert!(!index["text"].as_str().unwrap().contains("BODY_SENTINEL"));assert_eq!(index["sources"][0]["delivery"],"index_only");continue;}
  let mut access=LibraryAccess::conversation(&state,&conv,"fixture").unwrap();access.explicit=case["explicit"]==true;
  let request=if let Some(path)=case["path"].as_str() {LibraryRequest::File{name:"procedure".into(),path:path.into(),offset:0,revision:None}}else if case["companion"]==true {LibraryRequest::File{name:"procedure".into(),path:"notes.md".into(),offset:0,revision:None}}else{LibraryRequest::Skill{name:"procedure".into(),revision:case["revision"].as_str().map(str::to_string)}};
  let result=library::execute(&state,&access,request);assert_eq!(result.is_ok(),case["expected"]==true,"{}: {result:?}",case["id"]);
  if case["companion"]==true {assert_eq!(result.as_ref().unwrap()["content"],"COMPANION");}
  if case["unicode"]==true {let first=result.unwrap();let revision=first["revision"].as_str().unwrap();let mut rebuilt=first["instructions"].as_str().unwrap().to_string();let mut next=first["next_offset"].as_u64();while let Some(offset)=next {let page=library::execute(&state,&access,LibraryRequest::File{name:"procedure".into(),path:"SKILL.md".into(),offset,revision:Some(revision.into())}).unwrap();rebuilt.push_str(page["content"].as_str().unwrap());next=page["next_offset"].as_u64();}assert_eq!(rebuilt,body);}
 }
}
#[tokio::test]
async fn debate_manifest_rejects_a_changed_library_even_without_revision_argument() {
 let (_dir,state,conv)=fixture();let doc=material(&state,"reference","reference","old","",true);let manifest=crate::library::manifest(&state).unwrap();
 crate::library::MANIFEST.scope(manifest,async {
  state.with_db(|db|db.execute("UPDATE knowledge_documents SET content='new' WHERE id=?1",[&doc])).unwrap();
  assert!(knowledge::read_reference(&state,&conv,&doc,0).unwrap_err().contains("revision_changed"));
 }).await;
}

#[tokio::test]
async fn unsupported_http_tools_use_explicit_text_compatibility() {
 use crate::{openrouter::{self,Provider},test_http::{Fixture,Reply}};use std::sync::{Arc,atomic::AtomicBool};
 let (_dir,state,conv)=fixture();openrouter::save(&state,Provider::OpenAi,"model","sk-fixture",false).unwrap();state.append(&conv,"user","question","success").unwrap();
 let mut rejected=Reply::json(json!({"error":{"message":"tools are not supported"}}));rejected.status=400;
 let final_reply=Reply::json(json!({"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"FINAL"}]}]}));
 let fixture=Fixture::start(vec![rejected,final_reply]).await;
 openrouter::complete_at(&state,&conv,Provider::OpenAi,Arc::new(AtomicBool::new(false)),&fixture.base,None).await.unwrap();
 let requests=fixture.requests.lock().unwrap();assert!(requests[0]["tools"].as_array().is_some_and(|t|!t.is_empty()));assert!(requests[1]["tools"].as_array().is_none_or(|t|t.is_empty()));assert!(requests[1].to_string().contains("zgodności tekstowej"));drop(requests);
 assert!(state.messages(&conv).unwrap().to_string().contains("model nie obsługuje narzędzi"));fixture.finish().await;
}
#[test]
fn editor_rejects_stale_metadata_and_explicit_grant_expires_next_turn() {
 let (_dir,state,conv)=fixture();let id=material(&state,"skill","manual","---\nname: manual\ndisable-model-invocation: true\n---\nBODY","",true);
 state.append(&conv,"user","/manual","success").unwrap();assert!(crate::library::invoke(&state,&conv,"/manual").unwrap().is_some());assert!(skills::load_skill(&state,"manual",&conv).is_ok());
 state.append(&conv,"user","next turn","success").unwrap();assert!(skills::load_skill(&state,"manual",&conv).is_err());
 let doc=knowledge::get(&state,&id).unwrap();let revision=doc["revision"].as_str().unwrap();let content=doc["content"].as_str().unwrap();
 crate::library_metadata::save(&state,&id,json!({"description":"first"}),"",None,content,Some(revision)).unwrap();
 assert!(crate::library_metadata::save(&state,&id,json!({"description":"stale"}),"",None,content,Some(revision)).unwrap_err().contains("revision_changed"));
}

#[test]
fn review_regressions_cover_cumulative_budget_history_polish_names_and_warnings() {
 let (_dir,state,conv)=fixture();let id=material(&state,"reference","long","ż".repeat(20000).as_str(),"",true);
 let mut session=crate::library::ReadSession::new();let request=json!({"library_request":{"kind":"read_reference","id":id,"offset":0}}).to_string();
 session.consume(&state,&conv,"openai",&request).unwrap();
 assert!(crate::context_budget::estimate_tokens(&session.transcript)<=crate::autonomy::settings(&state).unwrap().library_tokens as usize/2);
 let second=session.consume(&state,&conv,"openai",&request);assert!(second.is_err() || session.remaining(&state)<128);
 let usage=knowledge::usage(&state,&conv).unwrap();let delivered=usage.as_array().unwrap().iter().find(|r|r["path"]=="read_reference").unwrap()["sources"][0]["fragment"].as_str().unwrap().to_string();
 state.with_db(|db|db.execute("UPDATE knowledge_documents SET content='NEW_VERSION' WHERE id=?1",[&id])).unwrap();assert_eq!(knowledge::usage(&state,&conv).unwrap().as_array().unwrap().iter().find(|r|r["path"]=="read_reference").unwrap()["sources"][0]["fragment"],delivered);
 material(&state,"skill","zolw","---\nname: żółw\nallowed-tools: Bash\n---\nKrok: $ARGUMENTS","",true);
 assert!(crate::library::invoke(&state,&conv,"/żółw main.rs").unwrap().unwrap().contains("main.rs"));
 let warnings=crate::library_metadata::warnings("skill","---\nname: test\nallowed-tools: Bash\n---\nshort");assert!(warnings.iter().any(|w|w["kind"]=="ignored" && w["field"]=="allowed-tools"));assert!(warnings.iter().any(|w|w["kind"]=="recommended"));
}

#[test]
fn null_revisions_match_strict_provider_contract_and_provider_policy_is_identical() {
 let registry=crate::tool_registry::ToolRegistry::from_schema(&crate::library::response_schema()).unwrap();
 for operation in [json!({"kind":"load_skill","name":"review","revision":null}),json!({"kind":"read_skill_file","name":"review","path":"SKILL.md","offset":0,"revision":null}),json!({"kind":"read_reference","id":"ref","offset":0,"revision":null})] {
  let normalized=registry.normalize_call("cpt_diagnostics",&json!({"explanation":"read","operation":operation}).to_string()).unwrap();
  serde_json::from_value::<crate::diagnostics::Operation>(normalized["proposal"]["operation"].clone()).unwrap();
 }
 let (_dir,state,conv)=fixture();let id=material(&state,"reference","reference","SAME_BODY","",true);let mut revisions=std::collections::HashSet::new();
 for provider in ["ai_proxy","openai","openrouter","claude_code","codex"] {let value=crate::library::from_json(&state,&conv,provider,json!({"kind":"read_reference","id":id,"offset":0})).unwrap();assert_eq!(value["content"],"SAME_BODY");revisions.insert(value["revision"].as_str().unwrap().to_string());assert!(crate::library::from_json(&state,&conv,provider,json!({"kind":"read_reference","id":id,"conversation_id":"foreign"})).is_err());}
 assert_eq!(revisions.len(),1);
}

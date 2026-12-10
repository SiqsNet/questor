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

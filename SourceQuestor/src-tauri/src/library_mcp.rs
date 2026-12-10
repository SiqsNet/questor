use crate::{library::{LibraryAccess,LibraryRequest},store::AppState};
use serde_json::{json,Value};
use std::sync::Arc;

pub fn definitions()->Vec<Value> {
    let string=json!({"type":"string"});let offset=json!({"type":"integer","minimum":0});
    vec![
        ("search_library",json!({"query":string,"offset":offset}),vec!["query"]),
        ("load_skill",json!({"name":string,"revision":string}),vec!["name"]),
        ("read_skill_file",json!({"name":string,"path":string,"offset":offset,"revision":string}),vec!["name","path"]),
        ("read_reference",json!({"id":string,"offset":offset,"revision":string}),vec!["id"]),
    ].into_iter().map(|(name,properties,required)|json!({"name":name,"description":format!("Biblioteka Quaestora — {name}. Odczyt snapshotu, bez wykonywania poleceń. Przy doczytywaniu podaj revision i next_offset poprzedniej strony."),"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}})).collect()
}
pub fn call(state:Arc<AppState>,task:&str,name:&str,mut args:Value)->Result<Value,String> {
    if !crate::agent_runtime::active(&state,task) {return Err("Wywołanie biblioteki nie pochodzi z aktywnego zadania CLI aplikacji".into());}
    if !crate::library::NAMES.contains(&name) {return Err("Nieznane narzędzie biblioteki".into());}
    let access=LibraryAccess::task(&state,task,if state.codex.active(task){"codex"}else{"claude_code"})?;
    let fields=args.as_object_mut().ok_or("Argumenty biblioteki muszą być obiektem")?;
    if fields.contains_key("kind") {return Err("Rodzaj operacji określa nazwa narzędzia".into());}
    fields.insert("kind".into(),json!(name));
    let request:LibraryRequest=serde_json::from_value(args).map_err(|e|e.to_string())?;
    let value=crate::library::execute(&state,&access,request)?;
    Ok(json!({"content":[{"type":"text","text":value.to_string()}],"isError":false}))
}

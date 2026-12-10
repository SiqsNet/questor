//! Foldery rozmów i ręczna kolejność w panelu bocznym (migracja 7 `conversation-folders`).
//! Jeden poziom folderów. Rozmowa jest w jednym folderze albo bez folderu; przypięte tworzą osobną sekcję na górze.
//! Kolejność w sekcji to `conversations.sort_order` (rosnąco); nowa rozmowa trafia na górę.
use crate::store::{id, now, AppState};
use rusqlite::{params, Connection};
use serde_json::{json, Value};

pub fn install(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS conversation_folders(id TEXT PRIMARY KEY, name TEXT NOT NULL, sort_order INTEGER NOT NULL DEFAULT 0,
        collapsed INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);")
}

fn clean_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 { return Err("Nazwa folderu: od 1 do 80 znaków.".into()); }
    Ok(name.to_string())
}

pub fn list(state: &AppState) -> Result<Value, String> {
    state.with_read(|db| {
        let mut stmt = db.prepare("SELECT id,name,collapsed FROM conversation_folders ORDER BY sort_order,created_at")?;
        let rows = stmt.query_map([], |r| Ok(json!({"id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "collapsed": r.get::<_, bool>(2)?})))?;
        Ok(Value::Array(rows.collect::<rusqlite::Result<Vec<_>>>()?))
    })
}

/// Nowy folder (bez `id`) trafia na koniec listy; z `id` zmienia nazwę.
pub fn save(state: &AppState, folder_id: Option<String>, name: &str) -> Result<Value, String> {
    let name = clean_name(name)?;
    let folder = match folder_id {
        Some(folder) => {
            let changed = state.with_db(|db| db.execute("UPDATE conversation_folders SET name=?2 WHERE id=?1", params![folder, name]))?;
            if changed == 0 { return Err("Folder nie istnieje.".into()); }
            folder
        }
        None => {
            let folder = id();
            state.with_db(|db| db.execute("INSERT INTO conversation_folders(id,name,sort_order,created_at) VALUES(?1,?2,(SELECT coalesce(max(sort_order),0)+1 FROM conversation_folders),?3)", params![folder, name, now()]))?;
            folder
        }
    };
    state.changed();
    Ok(json!({"id": folder, "name": name}))
}

/// Usunięcie folderu nie usuwa rozmów: wracają do listy bez folderu.
pub fn delete(state: &AppState, folder_id: &str) -> Result<(), String> {
    state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        tx.execute("UPDATE conversations SET folder_id=NULL WHERE folder_id=?1", [folder_id])?;
        tx.execute("DELETE FROM conversation_folders WHERE id=?1", [folder_id])?;
        tx.commit()
    })?;
    state.changed();
    Ok(())
}

pub fn set_collapsed(state: &AppState, folder_id: &str, collapsed: bool) -> Result<(), String> {
    state.with_db(|db| db.execute("UPDATE conversation_folders SET collapsed=?2 WHERE id=?1", params![folder_id, collapsed]))?;
    state.changed();
    Ok(())
}

/// Przeniesienie rozmowy do sekcji (przypięte / folder / bez folderu) i nowa kolejność tej sekcji.
/// `order` to identyfikatory rozmów sekcji po upuszczeniu, razem z przenoszoną.
pub fn move_conversation(state: &AppState, conversation_id: &str, pinned: bool, folder_id: Option<String>, order: &[String]) -> Result<(), String> {
    if !order.iter().any(|item| item == conversation_id) { return Err("Kolejność nie zawiera przenoszonej rozmowy.".into()); }
    if order.len() > 10_000 { return Err("Za długa lista rozmów.".into()); }
    state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        if let Some(folder) = &folder_id {
            tx.query_row("SELECT 1 FROM conversation_folders WHERE id=?1", [folder], |_| Ok(()))?;
            tx.execute("UPDATE conversations SET pinned=?2,folder_id=?3 WHERE id=?1", params![conversation_id, pinned, folder])?;
        } else if pinned {
            // Przypięcie zostawia folder: po odpięciu rozmowa wraca do swojego folderu.
            tx.execute("UPDATE conversations SET pinned=1 WHERE id=?1", [conversation_id])?;
        } else {
            tx.execute("UPDATE conversations SET pinned=0,folder_id=NULL WHERE id=?1", [conversation_id])?;
        }
        for (index, item) in order.iter().enumerate() {
            tx.execute("UPDATE conversations SET sort_order=?2 WHERE id=?1", params![item, index as f64])?;
        }
        tx.commit()
    }).map_err(|e| if e.contains("no rows") || e.contains("Query returned no rows") { "Folder nie istnieje.".to_string() } else { e })?;
    state.changed();
    Ok(())
}

#[tauri::command]
pub fn conversation_folders(state: tauri::State<'_, std::sync::Arc<AppState>>) -> Result<Value, String> { list(&state) }
#[tauri::command]
pub fn folder_save(state: tauri::State<'_, std::sync::Arc<AppState>>, folder_id: Option<String>, name: String) -> Result<Value, String> { save(&state, folder_id, &name) }
#[tauri::command]
pub fn folder_delete(state: tauri::State<'_, std::sync::Arc<AppState>>, folder_id: String) -> Result<(), String> { delete(&state, &folder_id) }
#[tauri::command]
pub fn folder_collapse(state: tauri::State<'_, std::sync::Arc<AppState>>, folder_id: String, collapsed: bool) -> Result<(), String> { set_collapsed(&state, &folder_id, collapsed) }
#[tauri::command]
pub fn conversation_move(state: tauri::State<'_, std::sync::Arc<AppState>>, conversation_id: String, pinned: bool, folder_id: Option<String>, order: Vec<String>) -> Result<(), String> {
    move_conversation(&state, &conversation_id, pinned, folder_id, &order)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(&dir.path().join("t.sqlite3")).unwrap();
        (dir, state)
    }
    fn conv(state: &AppState) -> String { state.create().unwrap()["id"].as_str().unwrap().to_string() }
    fn rows(state: &AppState) -> Vec<(String, bool, Option<String>)> {
        state.conversations("", false).unwrap().as_array().unwrap().iter()
            .map(|c| (c["id"].as_str().unwrap().to_string(), c["pinned"].as_bool().unwrap(), c["folder_id"].as_str().map(str::to_string))).collect()
    }

    #[test]
    fn new_conversations_go_on_top_and_order_is_manual() {
        let (_d, state) = state();
        let (a, b, c) = (conv(&state), conv(&state), conv(&state));
        let ids = |state: &AppState| rows(state).into_iter().map(|r| r.0).collect::<Vec<_>>();
        assert_eq!(ids(&state), vec![c.clone(), b.clone(), a.clone()]);
        move_conversation(&state, &a, false, None, &[a.clone(), c.clone(), b.clone()]).unwrap();
        assert_eq!(ids(&state), vec![a.clone(), c.clone(), b.clone()]);
        // Aktywność w rozmowie nie zmienia ręcznej kolejności.
        state.with_db(|db| db.execute("UPDATE conversations SET updated_at='2999-01-01T00:00:00Z' WHERE id=?1", [&b])).unwrap();
        assert_eq!(ids(&state), vec![a, c, b]);
    }

    #[test]
    fn folders_pin_and_delete_keep_conversations() {
        let (_d, state) = state();
        let (a, b) = (conv(&state), conv(&state));
        let folder = save(&state, None, "  Projekty ").unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(list(&state).unwrap()[0]["name"], "Projekty");
        assert!(save(&state, None, "   ").is_err());
        save(&state, Some(folder.clone()), "Klienci").unwrap();
        move_conversation(&state, &a, false, Some(folder.clone()), &[a.clone()]).unwrap();
        assert!(rows(&state).contains(&(a.clone(), false, Some(folder.clone()))));
        // Przypięcie zachowuje folder, przeniesienie do „bez folderu” go czyści.
        move_conversation(&state, &a, true, None, &[a.clone()]).unwrap();
        assert!(rows(&state).contains(&(a.clone(), true, Some(folder.clone()))));
        move_conversation(&state, &b, false, Some(folder.clone()), &[b.clone()]).unwrap();
        set_collapsed(&state, &folder, true).unwrap();
        assert_eq!(list(&state).unwrap()[0]["collapsed"], true);
        assert!(move_conversation(&state, &b, false, Some("brak".into()), &[b.clone()]).is_err());
        assert!(move_conversation(&state, &b, false, None, &[a.clone()]).is_err());
        delete(&state, &folder).unwrap();
        assert_eq!(list(&state).unwrap().as_array().unwrap().len(), 0);
        assert_eq!(rows(&state).len(), 2);
        assert!(rows(&state).iter().all(|r| r.2.is_none()));
    }
}

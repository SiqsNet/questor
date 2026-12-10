use super::*;
use std::time::Duration;

fn open(name:&str)->(AppState,std::path::PathBuf) {
    let path=std::env::temp_dir().join(format!("limits-{name}-{}.sqlite3",id()));
    (AppState::open(&path).unwrap(),path)
}

#[test] fn turn_timeout_follows_settings_and_defaults_to_180() {
    let (state,path)=open("timeout");
    assert_eq!(crate::reliability::turn_timeout(&state),Duration::from_secs(180));
    let mut settings=crate::autonomy::settings(&state).unwrap();
    settings.model_call_timeout_seconds=240;
    crate::autonomy::save_settings(&state,settings).unwrap();
    assert_eq!(crate::reliability::turn_timeout(&state),Duration::from_secs(240));
    drop(state);let _=std::fs::remove_file(path);
}
#[test] fn timeout_message_reports_the_configured_limit() {
    let message=turn_timeout_message(Duration::from_secs(240));
    assert!(message.starts_with("[TASK_TIMEOUT]"));
    assert!(message.contains("240 s"));
    assert!(!message.contains("180"));
}
#[test] fn tool_error_notice_reports_configured_limit() {
    let text=tool_error_notice(Some(1),2,5);
    assert!(text.contains("Błąd 2 z 5 dopuszczalnych"),"{text}");
    assert!(text.contains("kod wyjścia 1"));
}
#[test] fn failure_limit_comes_from_settings() {
    let (state,path)=open("failures");
    assert_eq!(failed_steps_limit(&state),3);
    let mut settings=crate::autonomy::settings(&state).unwrap();
    settings.max_consecutive_failures=2;
    crate::autonomy::save_settings(&state,settings).unwrap();
    assert_eq!(failed_steps_limit(&state),2);
    drop(state);let _=std::fs::remove_file(path);
}
#[test] fn duplicate_step_follows_allowed_hints() {
    assert_eq!(duplicate_step(0,1),DuplicateStep::Hint);
    assert_eq!(duplicate_step(1,1),DuplicateStep::Stop);
    assert_eq!(duplicate_step(0,0),DuplicateStep::Stop);
    assert_eq!(duplicate_step(2,3),DuplicateStep::Hint);
    assert_eq!(duplicate_step(3,3),DuplicateStep::Stop);
}

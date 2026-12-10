use super::*;
#[test] fn watch_contract_is_capability_filtered_strict_and_available_to_both_providers() {
    assert!(!schema(false,false,false).to_string().contains("run_and_watch"));
    for shared in [true,false] {
        let schema=schema(true,shared,false);let registry=crate::tool_registry::ToolRegistry::from_schema(&schema).unwrap();
        let target=if shared{"shared_terminal"}else{"local"};
        let mut args=json!({"explanation":"Długi proces","command":"echo done","target":target,"working_directory":"","timeout_seconds":600});
        let value=registry.normalize_call("cpt_run_and_watch",&args.to_string()).unwrap();assert!(decode_proposal(value).is_ok());
        assert!(registry.openai_definitions().to_string().contains("cpt_run_and_watch"));assert!(registry.openrouter_definitions().to_string().contains("cpt_run_and_watch"));
        args["timeout_seconds"]=json!(7201);let value=registry.normalize_call("cpt_run_and_watch",&args.to_string()).unwrap();assert!(decode_proposal(value).is_err());
        args["timeout_seconds"]=json!(600);args["target"]=json!(if shared{"local"}else{"shared_terminal"});assert!(registry.normalize_call("cpt_run_and_watch",&args.to_string()).is_err());
        args["target"]=json!(target);args["extra"]=json!(true);assert!(registry.normalize_call("cpt_run_and_watch",&args.to_string()).is_err());
    }
}

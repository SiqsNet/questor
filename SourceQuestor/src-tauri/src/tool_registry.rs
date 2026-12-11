//! Native tool definitions and proposal normalization. No execution lives here.
//! Inspired by PicoClaw's capability-filtered registry; implemented for the existing approval gate.
use serde_json::{json, Value};

#[derive(Clone)]
pub struct ToolEntry {
    pub name:String,
    pub kind:String,
    pub description:String,
    pub parameters:Value,
}

pub struct ToolRegistry {entries:Vec<ToolEntry>}
impl ToolRegistry {
    pub fn from_schema(schema:&Value)->Result<Self,String> {
        let variants=schema["properties"]["proposal"]["anyOf"].as_array()
            .ok_or("[TOOL_REGISTRY] Brak schematu narzędzi dla tej tury.")?;
        let mut entries:Vec<ToolEntry>=Vec::new();
        for variant in variants {
            let kind=variant["properties"]["kind"]["enum"][0].as_str()
                .filter(|kind|!kind.is_empty() && kind.len()<=48 && kind.bytes().all(|c|c.is_ascii_lowercase() || c==b'_'))
                .ok_or("[TOOL_REGISTRY] Niepoprawna nazwa rodzaju działania.")?;
            if entries.iter().any(|entry|entry.kind==kind) {return Err("[TOOL_REGISTRY] Powtórzona definicja narzędzia.".into());}
            let mut parameters=variant.clone();
            parameters["properties"].as_object_mut().ok_or("[TOOL_REGISTRY] Brak parametrów narzędzia.")?.remove("kind");
            parameters["required"].as_array_mut().ok_or("[TOOL_REGISTRY] Brak listy wymaganych parametrów.")?.retain(|field|field!="kind");
            parameters["additionalProperties"]=json!(false);
            let description=match kind {
                "final"=>"Zakończ turę odpowiedzią dla użytkownika. Nie deklaruj wykonania działań bez wyniku.",
                "powershell"=>if cfg!(windows) {"Przygotuj skrypt PowerShell do zatwierdzenia przez użytkownika. To wywołanie nie uruchamia skryptu."} else {"Przygotuj skrypt lokalnej powłoki (bash albo PowerShell 7, zgodnie z instrukcją systemową) do zatwierdzenia przez użytkownika. To wywołanie nie uruchamia skryptu."},
                "diagnostics"=>"Przygotuj ograniczoną operację tylko do odczytu do zatwierdzenia: logi aplikacji, rozpoznanie projektu (scan_project), skan rozmiaru folderu odczyt treści wskazanych plików z limitami (read_files) wczytanie skilla z biblioteki użytkownika (load_skill, read_skill_file) albo pamięć długoterminowa (memory_search, memory_read, memory_save, memory_forget). To wywołanie nie odczytuje danych.",
                "ssh_session"=>"Przygotuj polecenie w udostępnionej sesji terminala (SSH albo lokalnej powłoki) do zatwierdzenia. Nie wykonuje polecenia.",
                "run_and_watch"=>"Przygotuj jedno skończone, nieinteraktywne polecenie do zatwierdzenia i nadzoru przez backend (1–7200 s). Bez pętli odpytywania modelu o postęp, bez automatycznego ponawiania. target local albo shared_terminal według schematu. Wykonanie dopiero po zgodzie.",
                "stage_plan"=>crate::stage_plan::INSTRUCTIONS,
                "browser_click"=>"Przygotuj kliknięcie elementu z bieżącego odczytu udostępnionej karty. Wymaga zatwierdzenia.",
                "browser_action"=>"Akcja na udostępnionej karcie: type (wpisz tekst w pole), press (klawisz), scroll, goto (w tej samej domenie), wait, read_html (HTML fragmentu), console (konsola przeglądarki). Odczyty, scroll i wait nie wymagają zatwierdzenia; type, press i goto tak.",
                "delegate"=>"Zleć zadanie agentowi (claude_code, openai albo openrouter) do zatwierdzenia przez użytkownika. Wynik wróci asynchronicznie; nie deklaruj wykonania.",
                "app_config"=>"Przygotuj zmianę konfiguracji aplikacji do zatwierdzenia.",
                _=>"Przygotuj działanie opisane w schemacie. Wykonanie odbywa się wyłącznie zgodnie z uprawnieniami aplikacji.",
            };
            entries.push(ToolEntry{name:format!("cpt_{kind}"),kind:kind.into(),description:description.into(),parameters});
        }
        if entries.is_empty() {return Err("[TOOL_REGISTRY] Brak dozwolonych narzędzi.".into());}
        Ok(Self{entries})
    }
    #[cfg(test)]
    pub fn catalog(&self)->Value {json!(self.entries.iter().map(|entry|json!({"name":entry.name,"kind":entry.kind,"description":entry.description,"parameters":entry.parameters})).collect::<Vec<_>>())}
    pub fn openai_definitions(&self)->Value {json!(self.entries.iter().map(|entry|json!({"type":"function","name":entry.name,"description":entry.description,"parameters":strict_schema(entry.parameters.clone()),"strict":true})).collect::<Vec<_>>())}
    pub fn openrouter_definitions(&self)->Value {json!(self.entries.iter().map(|entry|json!({"type":"function","function":{"name":entry.name,"description":entry.description,"parameters":strict_schema(entry.parameters.clone()),"strict":true}})).collect::<Vec<_>>())}
    pub fn normalize_call(&self,name:&str,arguments:&str)->Result<Value,Value> {
        let entry=self.entries.iter().find(|entry|entry.name==name).ok_or_else(||json!({"reason":"unknown_tool"}))?;
        if arguments.len()>800_000 {return Err(json!({"reason":"tool_arguments_too_large"}));}
        let mut parameters:Value=serde_json::from_str(arguments).map_err(|_|json!({"reason":"invalid_tool_arguments_json"}))?;
        omit_optional_nulls(&mut parameters,&entry.parameters,0);
        if !matches_schema(&parameters,&entry.parameters,0) {return Err(json!({"reason":"invalid_tool_arguments","kind":entry.kind}));}
        parameters.as_object_mut().ok_or_else(||json!({"reason":"tool_arguments_not_object"}))?.insert("kind".into(),json!(entry.kind));
        Ok(json!({"proposal":parameters}))
    }
}

// Current proposal schemas use only this deliberately small JSON Schema subset.
// Strict provider schemas require every property; optional input is represented by null.
fn strict_schema(mut schema:Value)->Value {
    // IndexMut inserts a null when a key is absent. Inspecting an optional schema
    // keyword must not create e.g. anyOf:null (invalid JSON Schema).
    if let Some(variants)=schema.get_mut("anyOf").and_then(Value::as_array_mut) {for variant in variants {*variant=strict_schema(variant.take());}}
    if let Some(items)=schema.get_mut("items") {*items=strict_schema(items.take());}
    if schema["type"]=="object" {
        let required=schema["required"].as_array().cloned().unwrap_or_default();
        if let Some(properties)=schema.get_mut("properties").and_then(Value::as_object_mut) {for (key,value) in properties {let normalized=strict_schema(value.take());*value=if required.contains(&json!(key)){normalized}else{json!({"anyOf":[normalized,{"type":"null"}]})};}}
        schema["required"]=json!(schema["properties"].as_object().map(|p|p.keys().collect::<Vec<_>>()).unwrap_or_default());schema["additionalProperties"]=json!(false);
    }
    schema
}

// Providers require optional properties to be present as null. Translate only
// those nullable wire placeholders back to omission in the original contract.
fn omit_optional_nulls(value:&mut Value,schema:&Value,depth:usize) {
    if depth>16 {return;}
    if let Some(variants)=schema["anyOf"].as_array() {
        for variant in variants {let mut candidate=value.clone();omit_optional_nulls(&mut candidate,variant,depth+1);if matches_schema(&candidate,variant,depth+1) {*value=candidate;return;}}
        return;
    }
    if schema["type"]=="object" {
        let Some(properties)=schema["properties"].as_object() else{return;};
        let Some(fields)=value.as_object_mut() else{return;};
        let required=schema["required"].as_array().cloned().unwrap_or_default();
        for (key,child) in properties {
            if fields.get(key).is_some_and(Value::is_null) && !required.contains(&json!(key)) && !matches_schema(&Value::Null,child,depth+1) {fields.remove(key);}
            else if let Some(value)=fields.get_mut(key) {omit_optional_nulls(value,child,depth+1);}
        }
    } else if schema["type"]=="array" {if let Some(items)=value.as_array_mut() {for item in items {omit_optional_nulls(item,&schema["items"],depth+1);}}}
}

// The typed core decoder remains the final semantic validator before success.
fn matches_schema(value:&Value,schema:&Value,depth:usize)->bool {
    if depth>16 {return false;}
    if let Some(variants)=schema["anyOf"].as_array() {return variants.iter().any(|variant|matches_schema(value,variant,depth+1));}
    if let Some(values)=schema["enum"].as_array() {if !values.contains(value) {return false;}}
    match schema["type"].as_str() {
        Some("object")=>{
            let Some(fields)=value.as_object() else {return false;};
            let Some(properties)=schema["properties"].as_object() else {return false;};
            if schema["required"].as_array().is_some_and(|required|required.iter().any(|name|name.as_str().is_none_or(|name|!fields.contains_key(name)))) {return false;}
            fields.iter().all(|(key,value)|match properties.get(key) {Some(schema)=>matches_schema(value,schema,depth+1),None=>schema["additionalProperties"]!=false})
        }
        Some("string")=>value.is_string(),Some("integer")=>value.as_i64().is_some() || value.as_u64().is_some(),
        Some("number")=>value.is_number(),Some("boolean")=>value.is_boolean(),Some("null")=>value.is_null(),
        Some("array")=>value.as_array().is_some_and(|items|items.iter().all(|item|matches_schema(item,&schema["items"],depth+1))),
        // Missing type is allowed only for an enum, never an unconstrained argument.
        None=>schema["enum"].is_array(),_=>false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn schema()->Value {json!({"properties":{"proposal":{"anyOf":[crate::core::tagged_schema("final",json!({"text":{"type":"string"}}),&["text"]),crate::core::tagged_schema("powershell",json!({"explanation":{"type":"string"},"script":{"type":"string"},"working_directory":{"type":"string"}}),&["explanation","script","working_directory"])]}}})}
    #[test]
    fn definitions_are_capability_filtered_and_calls_only_produce_proposals() {
        let registry=ToolRegistry::from_schema(&schema()).unwrap();
        assert_eq!(registry.catalog().as_array().unwrap().len(),2);
        assert_eq!(registry.openai_definitions()[1]["name"],"cpt_powershell");
        assert!(registry.openai_definitions()[1]["parameters"]["properties"].get("kind").is_none());
        assert_eq!(registry.openrouter_definitions()[1]["function"]["strict"],true);
        let args=json!({"explanation":"Test","script":"Write-Output TEST","working_directory":""}).to_string();
        let proposal=registry.normalize_call("cpt_powershell",&args).unwrap();
        assert_eq!(proposal["proposal"]["kind"],"powershell");
        assert!(crate::core::validate_agent_value(&proposal,&schema()).is_ok());
        assert!(registry.normalize_call("cpt_browser_click","{}").is_err());
        assert!(registry.normalize_call("cpt_powershell","{broken").is_err());
        assert!(registry.normalize_call("cpt_final",r#"{"text":"ok","kind":"powershell"}"#).is_err());
        assert!(registry.normalize_call("cpt_final",r#"{"text":123}"#).is_err());
    }
    #[test]
    fn final_wire_schema_has_no_null_array_keywords() {
        let registry=ToolRegistry::from_schema(&schema()).unwrap();
        let expected=json!({"type":"object","properties":{"text":{"type":"string"}},"required":["text"],"additionalProperties":false});
        assert_eq!(registry.openai_definitions()[0]["parameters"],expected);
        assert_eq!(registry.openrouter_definitions()[0]["function"]["parameters"],expected);
    }
    #[test]
    fn strict_objects_inside_array_items_require_all_fields() {
        let input=json!({"type":"array","items":{"type":"object","properties":{"name":{"type":"string"},"note":{"type":"string"}},"required":["name"]}});
        let strict=strict_schema(input);assert_eq!(strict["items"]["additionalProperties"],false);assert_eq!(strict["items"]["required"],json!(["name","note"]));
        assert!(strict["items"]["properties"]["note"]["anyOf"].as_array().unwrap().iter().any(|s|s["type"]=="null"));
        assert!(!strict["items"]["properties"]["name"].as_object().unwrap().contains_key("anyOf"));
    }

    #[test]
    fn optional_nulls_from_strict_wire_are_omitted_but_required_null_is_rejected() {
        let source=json!({"properties":{"proposal":{"anyOf":[crate::core::tagged_schema("app_config",json!({"explanation":{"type":"string"},"operation":crate::config::operation_schema()}),&["explanation","operation"])]}}});
        let registry=ToolRegistry::from_schema(&source).unwrap();
        let result=registry.normalize_call("cpt_app_config",&json!({"explanation":"change theme","operation":{"kind":"settings","theme":"dark","proxy_url":null,"shell":null,"timeout_seconds":null,"retention_days":null}}).to_string()).unwrap();
        assert_eq!(result["proposal"]["operation"],json!({"kind":"settings","theme":"dark"}));
        assert!(registry.normalize_call("cpt_app_config",&json!({"explanation":null,"operation":{"kind":"settings"}}).to_string()).is_err());
    }

}

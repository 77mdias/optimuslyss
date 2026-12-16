//! Workflow document, operations, validation, layout (native + wasm)
//!
//! No I/O here: the same code runs in the core (native) and in the UI (wasm32, ADR-10).

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// Validates a workflow document. Spike S-05 stub: the document must be a JSON object.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen(js_name = validateDocument))]
// `String` errors (not `JsError`) so the native core can call it too; wasm throws the string.
pub fn validate_document(json: &str) -> Result<(), String> {
    match serde_json::from_str::<serde_json::Value>(json) {
        Ok(serde_json::Value::Object(_)) => Ok(()),
        Ok(_) => Err("workflow document must be a JSON object".into()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_empty_object() {
        assert!(validate_document("{}").is_ok());
        assert!(validate_document("[]").is_err());
        assert!(validate_document("{").is_err());
    }
}

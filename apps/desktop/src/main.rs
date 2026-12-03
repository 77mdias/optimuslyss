//! Optimuslyss desktop host (Tauri v2). Only hosts: no business logic here (SRS §2.2).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// One `#[tauri::command]` per `oly-api` catalog command, plus `invoke_handler()`.
oly_api::tauri_commands!();

fn main() {
    tauri::Builder::default()
        .invoke_handler(invoke_handler())
        .run(tauri::generate_context!())
        .expect("failed to run the Tauri app");
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
    use tauri::{WebviewWindow, WebviewWindowBuilder, ipc::InvokeBody, webview::InvokeRequest};

    fn window(label: &str) -> WebviewWindow<MockRuntime> {
        let app = mock_builder()
            .invoke_handler(invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        WebviewWindowBuilder::new(&app, label, Default::default())
            .build()
            .unwrap()
    }

    fn invoke(w: &WebviewWindow<MockRuntime>, cmd: &str, body: Value) -> Result<Value, Value> {
        let url = if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        get_ipc_response(
            w,
            InvokeRequest {
                cmd: cmd.into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: url.parse().unwrap(),
                body: InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.into(),
            },
        )
        .map(|b| b.deserialize::<Value>().unwrap())
    }

    fn hello() -> Value {
        json!({"params": {"protocol_version": 1, "client": "test"}})
    }

    #[test]
    fn app_hello_over_ipc() {
        let r = invoke(&window("main"), "app_hello", hello()).unwrap();
        assert_eq!(r["version"], env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn other_windows_are_denied() {
        // The capability only covers `main`.
        assert!(invoke(&window("other"), "app_hello", hello()).is_err());
    }

    #[test]
    fn capability_grants_every_catalog_command() {
        let cap: Value = serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        let perms = cap["permissions"].as_array().unwrap();
        for c in oly_api::COMMANDS {
            let p = format!("allow-{}", c.tauri.replace('_', "-"));
            assert!(perms.contains(&Value::from(p.clone())), "missing {p}");
        }
    }

    /// `cargo test -p oly-desktop --release -- --ignored --nocapture ipc_latency`
    /// Host side only (ACL, routing, serde, command); the webview hop is not included.
    #[test]
    #[ignore]
    fn ipc_latency() {
        let w = window("main");
        let mut ms: Vec<f64> = (0..2000)
            .map(|_| {
                let t = std::time::Instant::now();
                invoke(&w, "app_hello", hello()).unwrap();
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        println!(
            "ipc app_hello n=2000 p50={:.3}ms p95={:.3}ms p99={:.3}ms",
            ms[1000], ms[1900], ms[1980]
        );
    }
}

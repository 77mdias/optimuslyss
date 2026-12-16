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
    fn stream_commands_take_a_channel() {
        let w = window("main");
        let params = json!({"topics": ["task.stream"]});
        // With the channel the call reaches the (stub) command...
        let err = invoke(
            &w,
            "app_subscribe",
            json!({"params": params, "onEvent": "__CHANNEL__:1"}),
        )
        .unwrap_err();
        assert_eq!(err["code"], "not_implemented");
        // ...without it Tauri refuses the arguments before the command runs.
        let err = invoke(&w, "app_subscribe", json!({"params": params})).unwrap_err();
        assert!(err.as_str().is_some_and(|e| e.contains("onEvent")), "{err}");
    }

    #[test]
    fn other_windows_are_denied() {
        // The capability only covers `main`; the ACL refuses before the arguments are read.
        let w = window("other");
        for c in oly_api::COMMANDS {
            let err = invoke(&w, c.tauri, hello()).unwrap_err();
            assert!(
                err.as_str().is_some_and(|e| e.contains("not allowed")),
                "{}: {err}",
                c.tauri
            );
        }
    }

    #[test]
    fn capability_grants_exactly_the_catalog_commands() {
        // Equality, not inclusion: nothing beyond the catalog (threat model M1, S-18).
        let cap: Value = serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        let mut perms: Vec<&str> = cap["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap())
            .collect();
        let mut want: Vec<String> = oly_api::COMMANDS
            .iter()
            .map(|c| format!("allow-{}", c.tauri.replace('_', "-")))
            .collect();
        perms.sort_unstable();
        want.sort_unstable();
        assert_eq!(perms, want);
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

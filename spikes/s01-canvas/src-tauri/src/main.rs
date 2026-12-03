use tauri::{AppHandle, WebviewUrl, WebviewWindowBuilder};

/// Writes the benchmark result to $S01_OUT and quits.
#[tauri::command]
fn finish(app: AppHandle, json: String) -> Result<(), String> {
    let out = std::env::var("S01_OUT").unwrap_or_else(|_| "s01-result.json".into());
    std::fs::write(&out, json).map_err(|e| e.to_string())?;
    app.exit(0);
    Ok(())
}

fn main() {
    // Query string for the page (ladder, seconds, label) comes from $S01_QUERY.
    let query = std::env::var("S01_QUERY").unwrap_or_default();
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![finish])
        .setup(move |app| {
            let url = WebviewUrl::App(format!("index.html?{query}").into());
            WebviewWindowBuilder::new(app, "main", url)
                .title("S-01 canvas benchmark")
                .fullscreen(true)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

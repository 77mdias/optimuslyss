fn main() {
    // `allow-<command>` / `deny-<command>` permissions for every catalog command,
    // so capabilities grant them by name (ADR-03, RNF-SEG-02).
    let names: Vec<&'static str> = oly_api::COMMANDS.iter().map(|c| c.tauri).collect();
    let manifest = tauri_build::AppManifest::new().commands(Vec::leak(names));
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri build script failed");
}

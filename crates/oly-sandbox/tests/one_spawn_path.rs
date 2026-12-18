//! A-08: the app starts an agent's process only through `oly_sandbox::spawn`;
//! other crates build commands with `oly_sandbox::command`.

use std::path::Path;

fn scan(dir: &Path, hits: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            let skip = name.starts_with('.')
                || name == "target"
                || name == "node_modules"
                || path.ends_with("crates/oly-sandbox");
            if !skip {
                scan(&path, hits);
            }
        } else if name.ends_with(".rs") {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            for (i, line) in text.lines().enumerate() {
                if line.contains("Command::new(") || line.contains("process::Command") {
                    hits.push(format!("{}:{}: {}", path.display(), i + 1, line.trim()));
                }
            }
        }
    }
}

#[test]
fn processes_start_only_in_oly_sandbox() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut hits = Vec::new();
    scan(&root, &mut hits);
    assert!(
        hits.is_empty(),
        "use oly_sandbox::command + oly_sandbox::spawn (A-08): {hits:#?}"
    );
}

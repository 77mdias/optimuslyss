//! Embeds the catalog and the trusted public keys (`docs/arquitetura/m1-plano.md` §5).
//!
//! - `catalog/catalog.json.minisig` committed (release, signed offline by the
//!   catalog key holder, D-4): used as is; only `keys/*.pub` are trusted.
//! - No committed signature (development, M1): the build makes a throwaway
//!   Ed25519 key, signs the JSON with it and trusts its public key for the
//!   embedded copy only (never for a downloaded catalog). The private key
//!   lives in this process and is dropped. A release build in this state
//!   fails unless `OLY_CATALOG_DEV=1` says it on purpose.

use std::fmt::Write as _;
use std::path::Path;
use std::{env, fs};

fn main() {
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).to_path_buf();
    let out = Path::new(&env::var("OUT_DIR").unwrap()).to_path_buf();
    let json_path = dir.join("catalog/catalog.json");
    let sig_path = dir.join("catalog/catalog.json.minisig");
    let keys_dir = dir.join("keys");
    println!("cargo:rerun-if-changed={}", json_path.display());
    println!("cargo:rerun-if-changed={}", sig_path.display());
    println!("cargo:rerun-if-changed={}", keys_dir.display());
    println!("cargo:rerun-if-env-changed=OLY_CATALOG_DEV");

    let mut keys: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir(&keys_dir) {
        let mut paths: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "pub"))
            .collect();
        paths.sort();
        for p in paths {
            println!("cargo:rerun-if-changed={}", p.display());
            let text = fs::read_to_string(&p).unwrap();
            let line = text
                .lines()
                .find(|l| !l.trim().is_empty() && !l.starts_with("untrusted comment:"))
                .unwrap_or_else(|| panic!("{} has no key line", p.display()));
            keys.push(line.trim().to_owned());
        }
    }

    let mut dev_key: Option<String> = None;
    let minisig = if !sig_path.exists() {
        let release = env::var("PROFILE").as_deref() == Ok("release");
        let allowed = env::var("OLY_CATALOG_DEV").as_deref() == Ok("1");
        if release && !allowed {
            panic!(
                "oly-catalog: catalog/catalog.json.minisig is missing. Sign the catalog with the \
                 production key (keys/README.md) or set OLY_CATALOG_DEV=1 for a development build."
            );
        }
        let json = fs::read(&json_path).unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&json).expect("catalog.json parses");
        let pair = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
            .unwrap();
        dev_key = Some(pair.pk.to_base64());
        let seq = doc["seq"].as_u64().expect("seq is an integer");
        let published_at = doc["published_at"].as_str().expect("published_at is text");
        let trusted = format!("seq:{seq} published_at:{published_at}");
        minisign::sign(
            Some(&pair.pk),
            &pair.sk,
            json.as_slice(),
            Some(&trusted),
            Some("development signature, made at build time"),
        )
        .unwrap()
        .into_string()
    } else {
        fs::read_to_string(&sig_path).unwrap()
    };
    fs::write(out.join("catalog.json.minisig"), minisig).unwrap();

    let mut rs = String::from("pub(crate) const TRUSTED_KEYS: &[&str] = &[\n");
    for k in &keys {
        writeln!(rs, "    {k:?},").unwrap();
    }
    writeln!(rs, "];\n/// Trusted for the embedded copy only.").unwrap();
    writeln!(rs, "pub(crate) const DEV_KEY: Option<&str> = {dev_key:?};").unwrap();
    fs::write(out.join("keys.rs"), rs).unwrap();
}

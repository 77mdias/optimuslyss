//! Local discovery (plan §6, D6, S-16).

mod common;

use common::{Reply, serve};
use oly_domain::Vendor;
use oly_providers::{BaseUrlError, ModelProvider, SocketOwner, detect_local, probe_local};

#[tokio::test]
async fn probe_recognises_each_server_and_checks_the_owner() {
    // `/api/version` as captured from Ollama 0.20.2.
    let ollama = serve(vec![Reply::json(200, r#"{"version":"0.20.2"}"#)]).await;
    let found = probe_local(Vendor::Ollama, "127.0.0.1", ollama.addr.port())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        found.base_url.as_str(),
        format!("http://127.0.0.1:{}/v1", ollama.addr.port())
    );
    assert_eq!(ollama.requests()[0].path(), "/api/version");
    // This test process owns the listener (Linux reads /proc/net/tcp; elsewhere unknown).
    let expected = if cfg!(target_os = "linux") {
        SocketOwner::SameUser
    } else {
        SocketOwner::Unknown
    };
    assert_eq!(found.owner, expected);

    let lmstudio = serve(vec![Reply::json(200, r#"{"object":"list","data":[]}"#)]).await;
    let found = probe_local(Vendor::Lmstudio, "127.0.0.1", lmstudio.addr.port())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lmstudio.requests()[0].path(), "/v1/models");
    assert_eq!(found.vendor, Vendor::Lmstudio);

    // Something else on the port.
    let other = serve(vec![Reply::with(200, "text/html", "<html></html>")]).await;
    assert_eq!(
        probe_local(Vendor::Ollama, "127.0.0.1", other.addr.port()).await,
        Ok(None)
    );
    // Nothing listening.
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    assert_eq!(
        probe_local(Vendor::Lmstudio, "127.0.0.1", closed).await,
        Ok(None)
    );
}

#[tokio::test]
async fn manual_endpoint_follows_the_base_url_rules() {
    assert_eq!(
        probe_local(Vendor::Ollama, "8.8.8.8", 11434).await,
        Err(BaseUrlError::PlainHttpToPublic)
    );
    assert_eq!(
        probe_local(Vendor::Ollama, "169.254.169.254", 80).await,
        Err(BaseUrlError::ForbiddenAddress)
    );
    assert_eq!(
        probe_local(Vendor::Ollama, "user@127.0.0.1", 80).await,
        Err(BaseUrlError::CredentialsOrQuery)
    );
    // IPv6 literals get their brackets; a closed port is just not found.
    assert_eq!(probe_local(Vendor::Ollama, "::1", 1).await, Ok(None));
}

/// Against a real Ollama on this machine: `cargo test -p oly-providers -- --ignored`.
#[tokio::test]
#[ignore = "needs a running Ollama on 127.0.0.1:11434"]
async fn real_ollama() {
    let found = detect_local().await;
    let ollama = found
        .iter()
        .find(|s| s.vendor == Vendor::Ollama)
        .expect("Ollama detected");
    eprintln!("ollama at {} owned by {:?}", ollama.base_url, ollama.owner);
    let p = common::provider(Vendor::Ollama, ollama.base_url.as_str(), None);
    let models = p.list_models().await.expect("model list");
    eprintln!("{} models", models.len());
}

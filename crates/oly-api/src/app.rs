use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{ApiError, CallContext};

/// Protocol version this build speaks (SRS §7.1).
pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct HelloParams {
    pub protocol_version: u32,
    /// Free-form client label, e.g. `web` or `desktop`.
    pub client: String,
    /// Interface language (`pt-BR`, `en`). The core uses it for the texts it
    /// builds itself (native dialogs, C-15) and to name the M1 default agent on
    /// the M2 migration (C-1). Optional: M1 clients do not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub locale: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Hello {
    pub name: String,
    pub version: String,
    pub protocol_version: u32,
}

/// `app.hello`: handshake. Spike S-06 shape; instance and mode come with `oly-core`.
pub async fn app_hello(ctx: &CallContext, params: HelloParams) -> Result<Hello, ApiError> {
    // Hosts accept the two previous versions too (SRS §7.1).
    if params.protocol_version > PROTOCOL_VERSION {
        return Err(ApiError::new("protocol_unsupported").with_param("supported", PROTOCOL_VERSION));
    }
    // The first hello with a locale migrates the default agent once (plan §3.1).
    ctx.core.hello(params.locale.as_deref()).await;
    Ok(Hello {
        name: "Optimuslyss".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol_version: PROTOCOL_VERSION,
    })
}

/// Empty params or result, for commands that need none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Empty {}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SubscribeParams {
    /// Topic families (`task.stream`, `task.updated`, `usage.recorded`,
    /// `provider.status`); a family also matches its `family:<id>` topics.
    pub topics: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Subscription {
    /// The families accepted; unknown ones are dropped.
    pub topics: Vec<String>,
}

/// `app.subscribe`: sends the events of `topics` to `ctx.events` until the sink
/// closes (webview reload, socket closed). Stream command: the host supplies the sink.
pub async fn app_subscribe(
    ctx: &CallContext,
    params: SubscribeParams,
) -> Result<Subscription, ApiError> {
    let sink = ctx
        .events
        .clone()
        .ok_or_else(|| ApiError::new("invalid_request"))?;
    Ok(Subscription {
        topics: ctx.core.subscribe(sink, &params.topics),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct OpenExternalParams {
    /// `https:` or `http:` only, without userinfo; anything else gets `invalid_params`.
    pub url: String,
}

/// `app.open_external`: opens a link in the system browser after a native
/// confirmation showing the host in punycode (no look-alike Unicode); the webview
/// itself never navigates away.
pub async fn app_open_external(
    ctx: &CallContext,
    params: OpenExternalParams,
) -> Result<Empty, ApiError> {
    ctx.core.open_external(&params.url).await?;
    Ok(Empty {})
}

#[cfg(test)]
pub(crate) const PENDING: &[&str] = &[];

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct PickedFolder {
    /// `None`: the user closed the dialog.
    pub path: Option<String>,
}

/// `app.pick_folder`: the host's native folder picker ("Adicionar pasta"). The
/// webview gets no file-system capability; widening still goes through
/// `agent.grants_put` and its native confirmation. `dialog_unavailable` on the server.
pub async fn app_pick_folder(ctx: &CallContext, _params: Empty) -> Result<PickedFolder, ApiError> {
    Ok(PickedFolder {
        path: ctx.core.pick_folder().await?,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct RevealFolderParams {
    /// A folder (never a file: opening a file could run it) that is an agent's
    /// own folder or one of its granted folders; else `path_forbidden`.
    pub path: String,
}

/// `app.reveal_folder`: opens the folder in the system file manager ("Abrir pasta").
pub async fn app_reveal_folder(
    ctx: &CallContext,
    params: RevealFolderParams,
) -> Result<Empty, ApiError> {
    ctx.core.reveal_folder(&params.path).await?;
    Ok(Empty {})
}

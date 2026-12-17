//! Provider hub and models (HUB-01, HUB-02, HUB-05).

use oly_domain::{Billing, Price, ProviderKind, ProviderStatus, ReasoningEffort, Vendor};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{ApiError, CallContext, Empty};

/// A configured provider. Never carries the key, only its last 4 characters.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Provider {
    pub id: String,
    pub kind: ProviderKind,
    pub vendor: Vendor,
    pub billing: Billing,
    pub label: String,
    pub base_url: Option<String>,
    /// Last 4 characters of the key, for display (SRS §5 `secrets.fingerprint`).
    pub key_hint: Option<String>,
    pub status: ProviderStatus,
    /// Plain-language reason when `status` is `error` or `blocked`; already redacted.
    pub status_detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ProviderList {
    pub providers: Vec<Provider>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ProviderRef {
    pub provider_id: String,
}

/// `provider.add_api_key` params. The key crosses the webview once, here, and is
/// never sent back.
#[derive(Clone, Serialize, Deserialize, Type)]
pub struct AddApiKeyParams {
    /// Paste the key again for this provider (`key_lost`, rotation): it keeps its
    /// id and origin (`vendor` must match; `base_url` and `label` are ignored),
    /// because a key only opens for the origin it was saved with (decision D-2).
    pub provider_id: Option<String>,
    /// `anthropic`, `openai`, `gemini`, `openrouter` or `openai_compat`.
    pub vendor: Vendor,
    pub label: String,
    /// Required for `openai_compat`; overrides the default for the others.
    pub base_url: Option<String>,
    pub key: String,
}

impl std::fmt::Debug for AddApiKeyParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AddApiKeyParams")
            .field("provider_id", &self.provider_id)
            .field("vendor", &self.vendor)
            .field("label", &self.label)
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct DetectLocalParams {
    /// `None`: probe Ollama on `127.0.0.1:11434` and LM Studio on `127.0.0.1:1234`.
    pub endpoint: Option<LocalEndpoint>,
}

/// A local server the owner typed in (HUB-02, "host e porta manualmente").
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct LocalEndpoint {
    /// `ollama` or `lmstudio`.
    pub vendor: Vendor,
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Model {
    pub id: String,
    pub label: String,
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
    /// `None`: not in the catalog, so cost shows "sem preço" (never invented).
    /// Local providers always get a zero price.
    pub price: Option<Price>,
    /// Levels the catalog declares for the model; empty hides the control (HUB-05).
    pub reasoning_levels: Vec<ReasoningEffort>,
    pub default_reasoning: Option<ReasoningEffort>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ModelList {
    pub models: Vec<Model>,
    /// Date of the catalog price table (CUS-02: always visible next to a cost).
    pub prices_as_of: Option<String>,
}

fn provider(v: oly_core::ProviderView) -> Provider {
    let p = v.row;
    Provider {
        id: p.id,
        kind: p.kind,
        vendor: p.vendor,
        billing: p.billing,
        label: p.label,
        base_url: p.base_url,
        key_hint: v.key_hint,
        status: p.status,
        status_detail: p.status_detail,
    }
}

/// `provider.list`.
pub async fn provider_list(ctx: &CallContext, _params: Empty) -> Result<ProviderList, ApiError> {
    let providers = ctx.core.provider_list().await?;
    Ok(ProviderList {
        providers: providers.into_iter().map(provider).collect(),
    })
}

/// `provider.add_api_key`: tests the key with a free call (model list); saves
/// only if it works (HUB-01). A bad key gets `invalid_api_key` and saves nothing.
pub async fn provider_add_api_key(
    ctx: &CallContext,
    params: AddApiKeyParams,
) -> Result<Provider, ApiError> {
    let AddApiKeyParams {
        provider_id,
        vendor,
        label,
        base_url,
        key,
    } = params;
    ctx.core
        .provider_add_api_key(provider_id, vendor, label, base_url, key)
        .await
        .map(provider)
}

/// `provider.detect_local`: probes loopback (or the given endpoint) and upserts
/// what answers; returns the local providers found (HUB-02).
pub async fn provider_detect_local(
    ctx: &CallContext,
    params: DetectLocalParams,
) -> Result<ProviderList, ApiError> {
    let endpoint = params.endpoint.map(|e| (e.vendor, e.host, e.port));
    let providers = ctx.core.provider_detect_local(endpoint).await?;
    Ok(ProviderList {
        providers: providers.into_iter().map(provider).collect(),
    })
}

/// `provider.test`: runs the same free call again and updates the status.
pub async fn provider_test(ctx: &CallContext, params: ProviderRef) -> Result<Provider, ApiError> {
    ctx.core
        .provider_test(&params.provider_id)
        .await
        .map(provider)
}

/// `provider.remove` ★: native confirmation, then deletes the provider and its
/// secret. Usage history stays.
pub async fn provider_remove(ctx: &CallContext, params: ProviderRef) -> Result<Empty, ApiError> {
    ctx.core.provider_remove(&params.provider_id).await?;
    Ok(Empty {})
}

/// `model.list`: the endpoint's live list joined with the catalog.
pub async fn model_list(ctx: &CallContext, params: ProviderRef) -> Result<ModelList, ApiError> {
    let (vendor, remote) = ctx.core.models(&params.provider_id).await?;
    let catalog = ctx.core.catalog();
    let models = remote
        .into_iter()
        .map(|r| {
            let meta = catalog.model_meta(vendor, &r.id);
            Model {
                label: meta
                    .map(|m| m.label.clone())
                    .or(r.label)
                    .unwrap_or_else(|| r.id.clone()),
                context_window: meta.and_then(|m| m.context_window).or(r.context_window),
                max_output_tokens: meta.and_then(|m| m.max_output),
                price: catalog.price(vendor, &r.id),
                reasoning_levels: meta.map(|m| m.reasoning_levels()).unwrap_or_default(),
                default_reasoning: meta.and_then(|m| m.default_reasoning()),
                id: r.id,
            }
        })
        .collect();
    Ok(ModelList {
        models,
        prices_as_of: Some(catalog.prices_as_of().to_owned()),
    })
}

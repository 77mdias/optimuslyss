//! Command and event catalog, router, call context (SRS ADR-03, §7).
//!
//! Every command is declared once in [`catalog!`] below. From that one list
//! this crate derives the JSON-RPC router ([`dispatch`]), the metadata used by
//! the bindings generator and the Tauri build script ([`COMMANDS`]), and the
//! [`tauri_commands!`] macro that the desktop host expands to get one
//! `#[tauri::command]` per catalog entry. This crate never depends on Tauri
//! or axum (ADR-01): the Tauri tokens are only emitted inside the host crate.

// Lets the exported macro use `::oly_api::...` paths here and in the hosts.
extern crate self as oly_api;
// Declares the edge api -> core now (SRS §4): a later core -> api dependency is a
// Cargo cycle error. The command bodies use `oly_core::Core` from M1 slice b4.
use oly_core as _;

mod app;
mod chat;
mod provider;
mod usage;
mod vault;

// The core owns these types (dependency rule, SRS §4); the API only re-exports them.
pub use app::*;
pub use chat::*;
pub use oly_domain::ApiError;
pub use oly_domain::events::*;
pub use provider::*;
pub use usage::*;
pub use vault::*;

/// Per-call context the host builds and passes to every command, never the UI
/// (SRS §7.1). The principal and instance join it with `oly-core`.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct CallContext {
    /// Where the events of a stream command go: the Tauri `Channel` passed to
    /// that command, or the WebSocket connection. `None` on a Tauri request command.
    pub events: Option<EventSink>,
}

impl CallContext {
    pub fn with_events(events: EventSink) -> Self {
        Self {
            events: Some(events),
        }
    }
}

fn invalid_params(e: serde_json::Error) -> ApiError {
    // Only the position: the serde message may echo user data.
    ApiError::new("invalid_params")
        .with_param("line", e.line())
        .with_param("column", e.column())
}

/// Static description of one catalog command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandInfo {
    /// Catalog name, also the JSON-RPC method (`app.hello`).
    pub method: &'static str,
    /// Tauri command name (`app_hello`), also the Rust function name.
    pub tauri: &'static str,
    /// Rust/TypeScript name of the parameters type.
    pub params: &'static str,
    /// Rust/TypeScript name of the result type.
    pub result: &'static str,
    /// Stream command: on Tauri it also takes an `onEvent` channel of [`CoreEvent`].
    pub stream: bool,
}

// shortcut: `$params`/`$result` must be plain type names (no `Vec<T>`, `()` or paths),
// because the Tauri macro prefixes them with `::oly_api::` and the bindings generator
// writes the name as the TS type; use a named struct until one needs otherwise.
macro_rules! catalog {
    (
        commands { $( $method:literal => $name:ident($params:ident) -> $result:ident; )* }
        streams { $( $smethod:literal => $sname:ident($sparams:ident) -> $sresult:ident; )* }
    ) => {
        /// Every command of the catalog, in declaration order, streams last.
        pub const COMMANDS: &[CommandInfo] = &[
            $(CommandInfo {
                method: $method,
                tauri: stringify!($name),
                params: stringify!($params),
                result: stringify!($result),
                stream: false,
            },)*
            $(CommandInfo {
                method: $smethod,
                tauri: stringify!($sname),
                params: stringify!($sparams),
                result: stringify!($sresult),
                stream: true,
            },)*
        ];

        /// JSON-RPC router: runs `method` with raw JSON `params`. On the
        /// WebSocket every call carries the connection's sink in `ctx.events`.
        pub async fn dispatch(
            ctx: &CallContext,
            method: &str,
            params: serde_json::Value,
        ) -> Result<serde_json::Value, ApiError> {
            match method {
                $($method => {
                    let params: $params =
                        serde_json::from_value(params).map_err(invalid_params)?;
                    let result = $name(ctx, params).await?;
                    serde_json::to_value(result).map_err(|_| ApiError::new("internal"))
                })*
                $($smethod => {
                    let params: $sparams =
                        serde_json::from_value(params).map_err(invalid_params)?;
                    let result = $sname(ctx, params).await?;
                    serde_json::to_value(result).map_err(|_| ApiError::new("internal"))
                })*
                _ => Err(ApiError::new("unknown_method").with_param("method", method)),
            }
        }

        /// Every type that crosses the boundary, for the bindings generator.
        pub fn types() -> specta::Types {
            specta::Types::default()
                .register::<ApiError>()
                .register::<CoreEvent>()
                $(.register::<$params>().register::<$result>())*
                $(.register::<$sparams>().register::<$sresult>())*
        }

        /// Expands, in the Tauri host crate, to one `#[tauri::command]` per
        /// catalog command plus `invoke_handler()` for `Builder::invoke_handler`.
        /// Stream commands take `on_event` (`onEvent` in JS), a `Channel` that
        /// becomes `ctx.events`; a failed send means the webview let it go.
        #[macro_export]
        macro_rules! tauri_commands {
            () => {
                $(
                    #[::tauri::command]
                    async fn $name(
                        params: ::oly_api::$params,
                    ) -> ::std::result::Result<::oly_api::$result, ::oly_api::ApiError> {
                        ::oly_api::$name(&::oly_api::CallContext::default(), params).await
                    }
                )*
                $(
                    #[::tauri::command]
                    async fn $sname<R: ::tauri::Runtime>(
                        webview: ::tauri::Webview<R>,
                        params: ::oly_api::$sparams,
                        on_event: ::tauri::ipc::Channel<::oly_api::CoreEvent>,
                    ) -> ::std::result::Result<::oly_api::$sresult, ::oly_api::ApiError> {
                        // One subscription per webview: a reload subscribes again under the same key.
                        let key = ::std::format!("tauri:{}", webview.label());
                        let sink = ::oly_api::EventSink::new(key, move |e| on_event.send(e).is_ok());
                        ::oly_api::$sname(&::oly_api::CallContext::with_events(sink), params).await
                    }
                )*

                fn invoke_handler<R: ::tauri::Runtime>(
                ) -> impl Fn(::tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
                    ::tauri::generate_handler![$($name,)* $($sname,)*]
                }
            };
        }
    };
}

catalog! {
    commands {
        "app.hello" => app_hello(HelloParams) -> Hello;
        "app.open_external" => app_open_external(OpenExternalParams) -> Empty;
        "catalog.status" => catalog_status(Empty) -> CatalogStatus;
        "provider.list" => provider_list(Empty) -> ProviderList;
        "provider.add_api_key" => provider_add_api_key(AddApiKeyParams) -> Provider;
        "provider.detect_local" => provider_detect_local(DetectLocalParams) -> ProviderList;
        "provider.test" => provider_test(ProviderRef) -> Provider;
        "provider.remove" => provider_remove(ProviderRef) -> Empty;
        "model.list" => model_list(ProviderRef) -> ModelList;
        "chat.send" => chat_send(ChatSendParams) -> ChatSent;
        "chat.history" => chat_history(ChatHistoryParams) -> MessagePage;
        "thread.list" => thread_list(ThreadListParams) -> ThreadPage;
        "thread.rename" => thread_rename(ThreadRenameParams) -> Empty;
        "thread.delete" => thread_delete(ThreadRef) -> Empty;
        "task.cancel" => task_cancel(TaskRef) -> Empty;
        "usage.summary" => usage_summary(UsageSummaryParams) -> UsageSummary;
        "vault.status" => vault_status(Empty) -> VaultStatus;
        "vault.unlock" => vault_unlock(VaultPasswordParams) -> VaultStatus;
        "vault.set_password" => vault_set_password(VaultPasswordParams) -> VaultStatus;
    }
    streams {
        "app.subscribe" => app_subscribe(SubscribeParams) -> Subscription;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn dispatch_runs_command() {
        let out = dispatch(
            &CallContext::default(),
            "app.hello",
            json!({"protocol_version": 1, "client": "test"}),
        )
        .await
        .unwrap();
        assert_eq!(out["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(out["protocol_version"], PROTOCOL_VERSION);
    }

    #[tokio::test]
    async fn dispatch_rejects_unknown_method_and_bad_params() {
        let err = dispatch(&CallContext::default(), "nope.nope", json!({}))
            .await
            .unwrap_err();
        assert_eq!(err.code, "unknown_method");
        let err = dispatch(&CallContext::default(), "app.hello", json!({"client": 3}))
            .await
            .unwrap_err();
        assert_eq!(err.code, "invalid_params");
    }

    #[tokio::test]
    async fn hello_refuses_newer_protocol() {
        let err = dispatch(
            &CallContext::default(),
            "app.hello",
            json!({"protocol_version": PROTOCOL_VERSION + 1, "client": "test"}),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "protocol_unsupported");
    }

    #[tokio::test]
    async fn m1_contracts_are_routed_and_not_implemented_yet() {
        let err = dispatch(&CallContext::default(), "provider.list", json!({}))
            .await
            .unwrap_err();
        assert_eq!(err.code, "not_implemented");
        let streams: Vec<_> = COMMANDS
            .iter()
            .filter(|c| c.stream)
            .map(|c| c.method)
            .collect();
        assert_eq!(streams, ["app.subscribe"]);
    }

    #[test]
    fn catalog_names_follow_convention() {
        // SRS §7.1: `domain.action` in the catalog becomes `domain_action` in Tauri.
        for c in COMMANDS {
            assert_eq!(c.method.replace('.', "_"), c.tauri);
        }
    }
}

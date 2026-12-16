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

mod app;
mod error;

pub use app::*;
pub use error::ApiError;

/// Per-call context the host builds and passes to every command, never the UI
/// (SRS §7.1). Empty for now: it will carry the transport, the session/principal,
/// the instance, a cancellation token and the event sink for streaming (M1).
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct CallContext {}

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
}

// shortcut: `$params`/`$result` must be plain type names (no `Vec<T>`, `()` or paths),
// because the Tauri macro prefixes them with `::oly_api::` and the bindings generator
// writes the name as the TS type; use a named struct until one needs otherwise.
macro_rules! catalog {
    ($( $method:literal => $name:ident($params:ident) -> $result:ident; )*) => {
        /// Every command of the catalog, in declaration order.
        pub const COMMANDS: &[CommandInfo] = &[$(CommandInfo {
            method: $method,
            tauri: stringify!($name),
            params: stringify!($params),
            result: stringify!($result),
        }),*];

        /// JSON-RPC router: runs `method` with raw JSON `params`.
        pub async fn dispatch(
            ctx: &CallContext,
            method: &str,
            params: serde_json::Value,
        ) -> Result<serde_json::Value, ApiError> {
            match method {
                $($method => {
                    let params: $params =
                        serde_json::from_value(params).map_err(ApiError::invalid_params)?;
                    let result = $name(ctx, params).await?;
                    serde_json::to_value(result).map_err(|_| ApiError::internal())
                })*
                _ => Err(ApiError::unknown_method(method)),
            }
        }

        /// Every type that crosses the boundary, for the bindings generator.
        pub fn types() -> specta::Types {
            specta::Types::default()
                .register::<ApiError>()
                $(.register::<$params>().register::<$result>())*
        }

        /// Expands, in the Tauri host crate, to one `#[tauri::command]` per
        /// catalog command plus `invoke_handler()` for `Builder::invoke_handler`.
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

                fn invoke_handler<R: ::tauri::Runtime>(
                ) -> impl Fn(::tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
                    ::tauri::generate_handler![$($name),*]
                }
            };
        }
    };
}

catalog! {
    "app.hello" => app_hello(HelloParams) -> Hello;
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

    #[test]
    fn catalog_names_follow_convention() {
        // SRS §7.1: `domain.action` in the catalog becomes `domain_action` in Tauri.
        for c in COMMANDS {
            assert_eq!(c.method.replace('.', "_"), c.tauri);
        }
    }
}

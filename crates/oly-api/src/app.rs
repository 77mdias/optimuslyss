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
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Hello {
    pub name: String,
    pub version: String,
    pub protocol_version: u32,
}

/// `app.hello`: handshake. Spike S-06 shape; instance and mode come with `oly-core`.
pub async fn app_hello(_ctx: &CallContext, params: HelloParams) -> Result<Hello, ApiError> {
    // Hosts accept the two previous versions too (SRS §7.1).
    if params.protocol_version > PROTOCOL_VERSION {
        return Err(ApiError::new("protocol_unsupported").with_param("supported", PROTOCOL_VERSION));
    }
    Ok(Hello {
        name: "Optimuslyss".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol_version: PROTOCOL_VERSION,
    })
}

//! Usage, cost (CUS-01, CUS-02) and catalog status (HUB-05). Contracts only.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{ApiError, CallContext, Empty};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum UsageGroup {
    Day,
    Provider,
    Model,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UsageSummaryParams {
    pub group_by: Vec<UsageGroup>,
    /// Local calendar days, `YYYY-MM-DD`, both inclusive.
    pub from: String,
    pub to: String,
    /// The interface's current UTC offset; days are cut at local midnight.
    pub utc_offset_minutes: i32,
}

/// One group. The `u64` totals go out as TS `number` (`specta(type = u32)`): exact
/// up to 2^53, far above any token or micro-USD total of one instance.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UsageRow {
    pub day: Option<String>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub turns: u32,
    #[specta(type = u32)]
    pub input_tokens: u64,
    #[specta(type = u32)]
    pub output_tokens: u64,
    #[specta(type = u32)]
    pub cache_read_tokens: u64,
    #[specta(type = u32)]
    pub cache_write_tokens: u64,
    #[specta(type = u32)]
    pub reasoning_tokens: u64,
    /// Micro-USD of the turns that have a price.
    #[specta(type = u32)]
    pub est_cost_musd: u64,
    /// Turns with no catalog price: the cost above leaves them out, and the panel says so.
    pub unpriced_turns: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UsageSummary {
    pub rows: Vec<UsageRow>,
    /// ISO-4217; `USD` in M1 (BRL with exchange rate comes later).
    pub currency: String,
    /// Date of the price table in use (CUS-02).
    pub prices_as_of: Option<String>,
    /// Catalog versions whose prices the rows used; more than one means the table changed.
    pub price_versions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSource {
    /// The copy compiled into this build.
    Embedded,
    /// A newer signed copy fetched from the project's releases (after M1).
    Downloaded,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct CatalogStatus {
    pub version: String,
    pub published_at: String,
    pub source: CatalogSource,
    pub prices_as_of: String,
}

/// `usage.summary`.
pub async fn usage_summary(
    _ctx: &CallContext,
    _params: UsageSummaryParams,
) -> Result<UsageSummary, ApiError> {
    Err(ApiError::not_implemented())
}

/// `catalog.status`.
pub async fn catalog_status(_ctx: &CallContext, _params: Empty) -> Result<CatalogStatus, ApiError> {
    Err(ApiError::not_implemented())
}

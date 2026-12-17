//! Usage, cost (CUS-01, CUS-02) and catalog status (HUB-05).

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
    ctx: &CallContext,
    params: UsageSummaryParams,
) -> Result<UsageSummary, ApiError> {
    use oly_core::repo::usage::Group;
    let group_by = params
        .group_by
        .iter()
        .map(|g| match g {
            UsageGroup::Day => Group::Day,
            UsageGroup::Provider => Group::Provider,
            UsageGroup::Model => Group::Model,
        })
        .collect();
    let s = ctx
        .core
        .usage_summary(group_by, params.from, params.to, params.utc_offset_minutes)
        .await?;
    Ok(UsageSummary {
        rows: s
            .rows
            .into_iter()
            .map(|r| UsageRow {
                day: r.day,
                provider_id: r.provider_id,
                model_id: r.model_id,
                turns: r.turns,
                input_tokens: r.input_tokens,
                output_tokens: r.output_tokens,
                cache_read_tokens: r.cache_read_tokens,
                cache_write_tokens: r.cache_write_tokens,
                reasoning_tokens: r.reasoning_tokens,
                est_cost_musd: r.est_cost_musd,
                unpriced_turns: r.unpriced_turns,
            })
            .collect(),
        currency: "USD".into(),
        prices_as_of: Some(ctx.core.catalog().prices_as_of().to_owned()),
        price_versions: s.price_versions,
    })
}

/// `catalog.status`.
pub async fn catalog_status(ctx: &CallContext, _params: Empty) -> Result<CatalogStatus, ApiError> {
    let c = ctx.core.catalog();
    Ok(CatalogStatus {
        version: c.version().to_owned(),
        published_at: c.published_at().to_owned(),
        source: match c.source() {
            oly_core::oly_catalog::Source::Downloaded => CatalogSource::Downloaded,
            _ => CatalogSource::Embedded,
        },
        prices_as_of: c.prices_as_of().to_owned(),
    })
}

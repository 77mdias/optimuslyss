//! `usage_events` (CUS-01): one row per model turn, kept when the thread,
//! task or provider is deleted.

use oly_domain::{Billing, TokenUsage, Vendor};
use rusqlite::{Connection, params};
use serde::Deserialize;

use super::to_text;

#[derive(Debug, Clone, PartialEq)]
pub struct NewUsage {
    pub id: String,
    /// ISO-8601 with an offset or `Z`; stored normalised to UTC milliseconds.
    pub at: String,
    pub provider_id: String,
    pub vendor: Vendor,
    pub model_id: String,
    pub billing: Billing,
    pub agent_id: Option<String>,
    pub task_id: Option<String>,
    pub usage: TokenUsage,
    pub duration_ms: u32,
    /// Micro-USD (D16); `None` when the catalog has no price (CUS-02).
    pub est_cost_musd: Option<u64>,
    pub price_version: Option<String>,
}

pub fn insert(conn: &Connection, u: &NewUsage) -> rusqlite::Result<()> {
    let cost = u
        .est_cost_musd
        .map(i64::try_from)
        .transpose()
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    // An unparsable `at` becomes NULL and fails NOT NULL.
    conn.execute(
        "INSERT INTO usage_events (id, at, instance_id, provider_id, vendor, model_id, billing, agent_id, task_id,
           input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, reasoning_tokens,
           duration_ms, est_cost_musd, price_version)
         VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ', ?2),
           (SELECT value FROM instance_meta WHERE key = 'instance_id'),
           ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            u.id,
            u.at,
            u.provider_id,
            to_text(&u.vendor),
            u.model_id,
            to_text(&u.billing),
            u.agent_id,
            u.task_id,
            u.usage.input,
            u.usage.output,
            u.usage.cache_read,
            u.usage.cache_write,
            u.usage.reasoning,
            u.duration_ms,
            cost,
            u.price_version,
        ],
    )?;
    Ok(())
}

/// `usage.summary` grouping. Closed: any other name fails deserialization (S-22),
/// and each variant maps to a fixed column, never to SQL text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Day,
    Provider,
    Model,
}

/// One group; a column the query did not group by is `None`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UsageRow {
    /// Local calendar day `YYYY-MM-DD`.
    pub day: Option<String>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub turns: u32,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
    /// Micro-USD of the turns that have a price.
    pub est_cost_musd: u64,
    /// Metered turns with no catalog price, left out of the cost.
    pub unpriced_turns: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    pub rows: Vec<UsageRow>,
    /// Catalog versions the rows used, sorted.
    pub price_versions: Vec<String>,
}

/// Totals between the local days `from` and `to` (`YYYY-MM-DD`, both inclusive),
/// days cut at local midnight for `utc_offset_minutes` (D8). Rows sorted by the
/// grouped columns.
pub fn summary(
    conn: &Connection,
    group_by: &[Group],
    from: &str,
    to: &str,
    utc_offset_minutes: i32,
) -> rusqlite::Result<Summary> {
    for (name, day) in [("from", from), ("to", to)] {
        let ok: bool = conn.query_row("SELECT date(?1) IS ?1", [day], |r| r.get(0))?;
        if !ok {
            return Err(rusqlite::Error::InvalidParameterName(name.into()));
        }
    }
    // Real offsets are between -12:00 and +14:00.
    if !(-14 * 60..=14 * 60).contains(&utc_offset_minutes) {
        return Err(rusqlite::Error::InvalidParameterName(
            "utc_offset_minutes".into(),
        ));
    }
    // UTC → local is `+offset minutes`; local midnight → UTC is `-offset minutes`.
    const RANGE: &str = "WITH r AS (
        SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1, printf('%d minutes', -?3)) AS lo,
               strftime('%Y-%m-%dT%H:%M:%fZ', ?2, '+1 day', printf('%d minutes', -?3)) AS hi)";
    let has = |g| group_by.contains(&g);
    let mut stmt = conn.prepare_cached(
        &[
            RANGE,
            "SELECT CASE WHEN ?4 THEN date(u.at, printf('%d minutes', ?3)) END,
                CASE WHEN ?5 THEN u.provider_id END,
                CASE WHEN ?6 THEN u.model_id END,
                count(*), sum(u.input_tokens), sum(u.output_tokens), sum(u.cache_read_tokens),
                sum(u.cache_write_tokens), sum(u.reasoning_tokens),
                COALESCE(sum(u.est_cost_musd), 0),
                sum(u.billing = 'metered' AND u.est_cost_musd IS NULL)
         FROM usage_events u, r WHERE u.at >= r.lo AND u.at < r.hi
         GROUP BY 1, 2, 3 ORDER BY 1, 2, 3",
        ]
        .concat(),
    )?;
    let rows = stmt
        .query_map(
            params![
                from,
                to,
                utc_offset_minutes,
                has(Group::Day),
                has(Group::Provider),
                has(Group::Model)
            ],
            |r| {
                // Sums of non-negative columns; rusqlite reads u64 only with `fallible_uint`.
                let sum = |r: &rusqlite::Row, i: usize| {
                    let v: i64 = r.get(i)?;
                    u64::try_from(v).map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            i,
                            rusqlite::types::Type::Integer,
                            Box::new(e),
                        )
                    })
                };
                Ok(UsageRow {
                    day: r.get(0)?,
                    provider_id: r.get(1)?,
                    model_id: r.get(2)?,
                    turns: r.get(3)?,
                    input_tokens: sum(r, 4)?,
                    output_tokens: sum(r, 5)?,
                    cache_read_tokens: sum(r, 6)?,
                    cache_write_tokens: sum(r, 7)?,
                    reasoning_tokens: sum(r, 8)?,
                    est_cost_musd: sum(r, 9)?,
                    unpriced_turns: r.get(10)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let price_versions = conn
        .prepare_cached(
            &[
                RANGE,
                "SELECT DISTINCT u.price_version FROM usage_events u, r
             WHERE u.at >= r.lo AND u.at < r.hi AND u.price_version IS NOT NULL ORDER BY 1",
            ]
            .concat(),
        )?
        .query_map(params![from, to, utc_offset_minutes], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Summary {
        rows,
        price_versions,
    })
}

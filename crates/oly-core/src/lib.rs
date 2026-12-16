//! Composition root: `Core::start(config, host)`.
//!
//! Dependency rule (SRS §4): hosts -> `oly-api` -> `oly-core` -> `oly-domain`.
//! The core never depends on `oly-api`; the event and error types it publishes
//! live in `oly-domain`, and `oly-api` re-exports them.

// The core publishes these to the hosts (events, errors); slice b4 builds on them.
pub use oly_domain::ApiError;
pub use oly_domain::events::{CoreEvent, EventSink};

//! Windows `spawn`: Job Object (`KILL_ON_JOB_CLOSE`, no breakaway, UI limits),
//! child created suspended, assigned, then resumed (A-22).
//! Filled by the (e) slice, `docs/arquitetura/m2-plano.md` §1.

// shortcut: links the dependency the (e) slice uses; drop it when the code lands.
use windows_sys as _;

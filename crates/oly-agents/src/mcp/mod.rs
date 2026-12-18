//! MCP client and process manager (EST-05, plan §6): one process per agent and
//! server, started on demand. The loopback bridge comes in M3 (D-M2-11).
//! Filled by the (c2) slice.

// shortcut: links the dependency the (c2) slice uses; drop it when the code lands.
use rmcp as _;

//! Seccomp filter for `shell_run` and MCP stdio (A-09, D-6): compiled in the
//! parent with `seccompiler`, installed in `pre_exec` before Landlock.
//! Filled by the (b2) slice, `docs/arquitetura/m2-plano.md` §1.

// shortcut: links the dependency the (b2) slice uses; drop it when the code lands.
use seccompiler as _;

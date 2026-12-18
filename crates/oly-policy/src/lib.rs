//! Permissions, provider terms gate, approvals (EST-04, SRS §11.3, §8.5).
//!
//! M2: [`decide`] says whether one tool call of an agent may run, must ask the
//! owner, or is refused. Pure and synchronous: the core resolves paths first
//! (with `cap-std`, relative to an opened granted root, A-05) and passes the
//! canonical result here, then audits the decision in the same transaction as
//! the action (A-21). Rules: `docs/arquitetura/m2-plano.md` §4 and
//! `docs/seguranca/ameacas-m2.md` (A-01, A-05, A-06, A-08, A-12).

use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use oly_domain::policy::{ApprovalAction, ApprovalPolicy, RiskLevel, RiskReason};

/// Policy refusals in one task before it ends with `policy_abuse` (A-01).
pub const MAX_DENIALS_PER_TASK: u32 = 20;
/// A pending approval expires after this, as a refusal (A-12).
pub const APPROVAL_TTL: Duration = Duration::from_secs(15 * 60);
/// Pending approvals of one task before it is paused (A-12).
pub const MAX_PENDING_PER_TASK: u32 = 10;
/// Approvals asked by one task in [`APPROVAL_BURST_WINDOW`] before it is paused (A-12).
pub const MAX_APPROVALS_PER_BURST: u32 = 30;
pub const APPROVAL_BURST_WINDOW: Duration = Duration::from_secs(10 * 60);

/// Everything the policy knows about one agent, built by the core from the
/// store. Paths are canonical (symlinks resolved, case-folded on Windows).
#[derive(Debug, Clone)]
pub struct AgentRules {
    /// `<data>/agents/<id>/work/`: read and write, always.
    pub work_dir: PathBuf,
    /// Granted folders; the most specific one decides.
    pub folders: Vec<FolderRule>,
    /// Paths no tool may touch, applied after resolution (A-05 item 4).
    pub deny: Vec<PathBuf>,
    pub exec_enabled: bool,
    /// "Rodar sem perguntar": `argv` prefixes.
    pub exec_allow: Vec<Vec<String>>,
    pub confirm: ApprovalPolicy,
    /// Saved by "Sempre" on an approval card.
    pub always: Vec<AlwaysRule>,
    /// Every command asks (Windows, D-7; Linux without Landlock, A-08.6).
    pub exec_always_asks: bool,
}

#[derive(Debug, Clone)]
pub struct FolderRule {
    pub path: PathBuf,
    pub read: bool,
    pub write: bool,
}

#[derive(Debug, Clone)]
pub struct AlwaysRule {
    pub action: ApprovalAction,
    /// Folder (canonical), command prefix, or `mcp:<server>/<tool>`.
    pub scope: String,
}

/// One tool call, as the core resolved it.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Request<'a> {
    Read {
        path: &'a Path,
    },
    List {
        path: &'a Path,
    },
    /// `exists`: replacing a file, not creating one.
    Write {
        path: &'a Path,
        exists: bool,
    },
    Delete {
        path: &'a Path,
    },
    Exec {
        argv: &'a [String],
        cwd: &'a Path,
        network: bool,
        /// Pipes, `;`, `&&`, `$()`, redirections, `bash -c`: asks every time (A-08).
        shell_syntax: bool,
    },
    McpTool {
        server: &'a str,
        tool: &'a str,
        /// Marked read-only by the user (server hints do not count, A-16).
        user_read_only: bool,
    },
}

/// State of the task the call belongs to.
#[derive(Debug, Clone, Copy, Default)]
pub struct TaskState {
    /// The task read outside content (D-8): risky actions ask whatever the policy says.
    pub tainted: bool,
    /// Policy refusals so far in this task.
    pub denials: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny(DenyReason),
    /// Ask the owner; the card and the native dialog show this.
    Ask {
        action: ApprovalAction,
        risk: RiskLevel,
        reasons: Vec<RiskReason>,
        /// Narrowest scope "Sempre" would save; `None` when not offered.
        always_scope: Option<String>,
    },
}

/// Why a call was refused; [`DenyReason::code`] goes to the audit log and to
/// the model as the tool error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DenyReason {
    /// No granted folder covers the path, or it lacks the right.
    OutsideGrants,
    /// On the deny list (instance data, CLI credentials, `~/.ssh`...).
    ForbiddenPath,
    /// The agent may not run commands.
    ExecDisabled,
    /// [`MAX_DENIALS_PER_TASK`] reached: the task ends.
    PolicyAbuse,
    /// Contract placeholder until the policy slice lands: refuse everything.
    NotImplemented,
}

impl DenyReason {
    pub fn code(self) -> &'static str {
        match self {
            Self::OutsideGrants => "outside_grants",
            Self::ForbiddenPath => "forbidden_path",
            Self::ExecDisabled => "exec_disabled",
            Self::PolicyAbuse => "policy_abuse",
            Self::NotImplemented => "not_implemented",
        }
    }
}

/// A "rodar sem perguntar" or "Sempre" command prefix that is refused
/// (`pattern_too_broad`, A-12, C-12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatternTooBroad;

impl std::fmt::Display for PatternTooBroad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("command pattern is too broad")
    }
}

impl std::error::Error for PatternTooBroad {}

/// Paths under the user's home no tool may touch, whatever the grants say
/// (A-05 item 4; CLI credentials and config dirs, SRS §8.3 rule 1a).
pub const HOME_DENY: &[&str] = &[
    // CLI credentials and config (Claude Code, Codex, agy, OpenCode).
    ".claude",
    ".claude.json",
    ".codex",
    ".gemini",
    ".config/antigravity",
    ".config/opencode",
    ".local/share/opencode",
    // Keys and tokens.
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".config/gcloud",
    ".config/gh",
    ".netrc",
    ".git-credentials",
    ".config/git/credentials",
    ".config/containers/auth.json",
    ".docker/config.json",
    ".kube",
    ".npmrc",
    ".pypirc",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".password-store",
    ".local/share/keyrings",
    ".local/share/kwalletd",
    ".kde/share/apps/kwallet",
    ".kde4/share/apps/kwallet",
    // Browser profiles.
    ".mozilla",
    ".config/google-chrome",
    ".config/chromium",
    ".config/BraveSoftware",
    ".config/microsoft-edge",
    ".config/vivaldi",
    "snap/firefox",
    "snap/chromium",
    ".var/app/org.mozilla.firefox",
    ".var/app/com.google.Chrome",
    ".var/app/org.chromium.Chromium",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Firefox",
    "Library/Application Support/BraveSoftware",
    "Library/Application Support/Microsoft Edge",
    "Library/Safari",
    "Library/Keychains",
    "AppData/Local/Google/Chrome/User Data",
    "AppData/Local/Microsoft/Edge/User Data",
    "AppData/Local/BraveSoftware",
    "AppData/Roaming/Mozilla/Firefox",
    // Windows credential vault and DPAPI keys.
    "AppData/Roaming/Microsoft/Credentials",
    "AppData/Local/Microsoft/Credentials",
    "AppData/Roaming/Microsoft/Protect",
];

/// File names that run later with the user's powers when they open the
/// project: writing them always asks (A-06).
const PROTECTED_FILES: &[&str] = &[
    ".envrc",
    ".mcp.json",
    ".npmrc",
    ".yarnrc",
    ".yarnrc.yml",
    "AGENTS.md",
    "CLAUDE.md",
    "GEMINI.md",
    "package.json",
];
/// Folders whose whole content is protected (A-06). `.husky` and `.githooks`
/// are where `core.hooksPath` usually points; `git config` itself always asks.
const PROTECTED_DIRS: &[&str] = &[
    ".vscode",
    ".claude",
    ".codex",
    ".gemini",
    ".opencode",
    ".cursor",
    ".husky",
    ".githooks",
];

/// Commands that ask every time, even when listed (A-08).
const ALWAYS_ASK_INSTALLERS: &[&str] = &["npm", "pnpm", "yarn", "pip", "pip3", "cargo"];

/// Wrappers that run the command after their options (`nice -n 5 rm x`): the
/// policy classifies the inner command, and a pattern may not start with one.
const WRAPPERS: &[&str] = &["nice", "nohup", "stdbuf", "timeout", "busybox"];

/// The only programs a one-word pattern may name (`ls` matches `ls -la`):
/// they read, or print, and run nothing (A-12). Not `rg`: `rg --pre <cmd>` runs a program.
const ONE_WORD_OK: &[&str] = &[
    "ls", "pwd", "cat", "head", "tail", "wc", "echo", "date", "whoami", "which", "tree", "du",
    "df", "grep", "true",
];

/// `<program> <subcommand>` pairs that run arbitrary code or packages, found
/// anywhere in the arguments (`pnpm --filter web exec x` too).
const TRAMPOLINE_SUBCOMMANDS: &[(&str, &str)] = &[
    ("pnpm", "dlx"),
    ("pnpm", "exec"),
    ("npm", "exec"),
    ("npm", "x"),
    ("yarn", "dlx"),
    ("yarn", "exec"),
    ("uv", "run"),
    ("uv", "tool"),
    ("go", "run"),
    ("pipx", "run"),
    ("git", "submodule"),
];

/// Interpreters and trampolines (A-12): they run whatever their arguments
/// say, so they ask every time and never enter "rodar sem perguntar".
/// `python*`, `sed` without `--sandbox`, `find -exec`, `git -c` and
/// [`TRAMPOLINE_SUBCOMMANDS`] are matched in [`is_trampoline`].
const TRAMPOLINES: &[&str] = &[
    "bash",
    "sh",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "pwsh",
    "powershell",
    "cmd",
    "node",
    "npx",
    "deno",
    "bun",
    "env",
    "xargs",
    "ssh",
    "sudo",
    "doas",
    "perl",
    "ruby",
    "php",
    "lua",
    "awk",
    "gawk",
    "mawk",
    "nawk",
    "make",
    "gmake",
    "py",
    "ipython",
    "pnpx",
    "bunx",
    "uvx",
];

/// The deny list of one instance: `instance_dir` (except the agent's own
/// `work/`, which [`decide`] lets through) and [`HOME_DENY`] under `home`.
/// The core adds the catalog's CLI paths and passes the result in
/// [`AgentRules::deny`].
pub fn default_deny(home: &Path, instance_dir: &Path) -> Vec<PathBuf> {
    std::iter::once(instance_dir.to_owned())
        .chain(HOME_DENY.iter().map(|p| home.join(p)))
        .collect()
}

/// Checks a "rodar sem perguntar" or "Sempre" command prefix, matched word by
/// word against `argv` (`git status` matches `git status -s`, not `git push`).
/// Refuses wildcards, one word but for [`ONE_WORD_OK`] (`git` alone would
/// let `git config core.fsmonitor ...` through), wrappers, interpreters and
/// trampolines (`bash -c`, `env x`, `python3`), and the commands that ask
/// every time (`rm`, `git push`).
pub fn check_pattern(prefix: &str) -> Result<(), PatternTooBroad> {
    let words: Vec<String> = prefix.split_whitespace().map(str::to_owned).collect();
    let prog = program(&words).unwrap_or_default();
    if words.is_empty()
        || words.iter().any(|w| w.contains(['*', '?']))
        || (words.len() == 1 && !ONE_WORD_OK.contains(&words[0].as_str()))
        || WRAPPERS.contains(&prog.as_str())
        || is_trampoline(&words)
        || always_asks(&words)
    {
        return Err(PatternTooBroad);
    }
    Ok(())
}

/// Decides one call. Fails closed: anything not covered is denied.
pub fn decide(rules: &AgentRules, request: &Request<'_>, task: TaskState) -> Decision {
    if task.denials >= MAX_DENIALS_PER_TASK {
        return Decision::Deny(DenyReason::PolicyAbuse);
    }
    match check(rules, request, task) {
        Err(_) if task.denials + 1 >= MAX_DENIALS_PER_TASK => {
            Decision::Deny(DenyReason::PolicyAbuse)
        }
        Err(reason) => Decision::Deny(reason),
        Ok(d) => d,
    }
}

fn check(
    rules: &AgentRules,
    request: &Request<'_>,
    task: TaskState,
) -> Result<Decision, DenyReason> {
    let taint = task.tainted;
    Ok(match *request {
        Request::Read { path } | Request::List { path } => {
            locate(rules, path, false)?;
            Decision::Allow
        }
        Request::Write { path, exists } => {
            let outside = locate(rules, path, true)? == Place::Granted;
            let action = if is_protected(path) {
                ApprovalAction::WriteProtected
            } else {
                ApprovalAction::WriteOutside
            };
            let reasons = reasons([
                (
                    action == ApprovalAction::WriteProtected,
                    RiskReason::Protected,
                ),
                (outside, RiskReason::Outside),
                (outside && exists, RiskReason::NoUndo),
                (taint, RiskReason::Taint),
            ]);
            if action == ApprovalAction::WriteProtected || (outside && taint) {
                ask(action, reasons, None)
            } else if outside && rules.confirm.write_outside && !always_folder(rules, action, path)
            {
                ask(action, reasons, folder_scope(rules, path))
            } else {
                Decision::Allow
            }
        }
        Request::Delete { path } => {
            let outside = locate(rules, path, true)? == Place::Granted;
            let action = ApprovalAction::Delete;
            let reasons = reasons([
                (true, RiskReason::NoUndo),
                (outside, RiskReason::Outside),
                (taint, RiskReason::Taint),
            ]);
            if taint {
                ask(action, reasons, None)
            } else if rules.confirm.delete && !always_folder(rules, action, path) {
                ask(action, reasons, folder_scope(rules, path))
            } else {
                Decision::Allow
            }
        }
        Request::Exec {
            argv,
            cwd,
            network,
            shell_syntax,
        } => {
            locate(rules, cwd, true)?;
            if !rules.exec_enabled {
                return Err(DenyReason::ExecDisabled);
            }
            // A pattern saved before a rule got stricter no longer counts.
            let listed = rules
                .exec_allow
                .iter()
                .any(|p| starts_with_words(argv, p) && check_pattern(&p.join(" ")).is_ok());
            let forced = shell_syntax
                || always_asks(argv)
                || is_trampoline(argv)
                || rules.exec_always_asks
                || taint;
            let always = |a| always_command(rules, a, argv);
            let need_net =
                network && rules.confirm.exec_network && !always(ApprovalAction::ExecNetwork);
            let need_unlisted = !listed
                && rules.confirm.exec_unlisted
                && !always(ApprovalAction::ExecUnlisted)
                && !always(ApprovalAction::ExecNetwork);
            let action = if network {
                ApprovalAction::ExecNetwork
            } else {
                ApprovalAction::ExecUnlisted
            };
            let mut reasons = reasons([
                (network, RiskReason::Network),
                // A forced ask of a listed command still says the list did not cover it.
                (!listed || (forced && !taint), RiskReason::Unlisted),
                (taint, RiskReason::Taint),
            ]);
            if forced {
                ask(action, reasons, None)
            } else if need_net || need_unlisted {
                if !need_net {
                    reasons.retain(|r| *r != RiskReason::Network);
                }
                let action = if need_net {
                    ApprovalAction::ExecNetwork
                } else {
                    ApprovalAction::ExecUnlisted
                };
                ask(action, reasons, command_scope(argv))
            } else {
                Decision::Allow
            }
        }
        Request::McpTool { user_read_only, .. } => {
            if taint && !user_read_only {
                ask(ApprovalAction::McpTool, vec![RiskReason::Taint], None)
            } else {
                Decision::Allow
            }
        }
    })
}

#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// The agent's own `work/`.
    Work,
    /// A granted folder outside `work/`.
    Granted,
}

/// Where `path` falls for the agent, or why it may not touch it.
fn locate(rules: &AgentRules, path: &Path, write: bool) -> Result<Place, DenyReason> {
    // The core resolves paths; anything not absolute and normal fails closed.
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(DenyReason::OutsideGrants);
    }
    let in_work = within(path, &rules.work_dir);
    // The deny list holds the whole instance; only the agent's own `work/` inside it is let through.
    let denied = rules
        .deny
        .iter()
        .any(|d| within(path, d) && !(in_work && within(&rules.work_dir, d)));
    if denied {
        return Err(DenyReason::ForbiddenPath);
    }
    if in_work {
        return Ok(Place::Work);
    }
    let folder = rules
        .folders
        .iter()
        .filter(|f| within(path, &f.path))
        .max_by_key(|f| f.path.components().count());
    match folder {
        Some(f) if f.read && (!write || f.write) => Ok(Place::Granted),
        _ => Err(DenyReason::OutsideGrants),
    }
}

/// `path` is `base` or below it, compared by component (`/a/proj` does not
/// cover `/a/project2`), without case on Windows.
fn within(path: &Path, base: &Path) -> bool {
    let mut p = path.components();
    base.components()
        .all(|b| p.next().is_some_and(|c| same_component(c, b)))
}

#[cfg(windows)]
fn same_component(a: Component<'_>, b: Component<'_>) -> bool {
    a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
}

#[cfg(not(windows))]
fn same_component(a: Component<'_>, b: Component<'_>) -> bool {
    a == b
}

/// A-06 paths, anywhere in the tree (nested repos and submodules too). Names
/// compare without case: macOS and Windows file systems ignore it.
fn is_protected(path: &Path) -> bool {
    let names: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    let is = |n: &String, list: &[&str]| list.iter().any(|p| n.eq_ignore_ascii_case(p));
    let last = names.last();
    // `.git/hooks/**`, `.git/config`, and the same under `.git/modules/<m>/`.
    let git = names
        .iter()
        .position(|n| n == ".git")
        .map(|i| &names[i + 1..]);
    names.iter().any(|n| is(n, PROTECTED_DIRS))
        || last.is_some_and(|n| is(n, PROTECTED_FILES))
        || git.is_some_and(|rest| {
            rest.iter().any(|n| n == "hooks") || rest.last().is_some_and(|n| n == "config")
        })
}

/// Program name as typed or resolved: file name, lowercase, without the
/// Windows executable extension.
fn program(argv: &[String]) -> Option<String> {
    let name = Path::new(argv.first()?)
        .file_name()?
        .to_string_lossy()
        .to_lowercase();
    let stem = [".exe", ".cmd", ".bat", ".com", ".ps1"]
        .iter()
        .find_map(|ext| name.strip_suffix(ext))
        .unwrap_or(&name);
    Some(stem.to_owned())
}

/// The command a wrapper runs, recursively (`timeout 9 nice rm x` is `rm x`).
/// A wrapper without a command is itself.
fn inner_command(argv: &[String]) -> &[String] {
    let Some(prog) = program(argv) else {
        return argv;
    };
    let args = &argv[1..];
    let inner = match prog.as_str() {
        "nice" => skip_options(args, &["-n", "--adjustment"]),
        "nohup" => skip_options(args, &[]),
        "stdbuf" => skip_options(args, &["-i", "-o", "-e", "--input", "--output", "--error"]),
        // The duration comes before the command.
        "timeout" => skip_options(args, &["-s", "-k", "--signal", "--kill-after"])
            .get(1..)
            .unwrap_or_default(),
        // `busybox rm -rf x`: the applet is the command.
        "busybox" => args,
        _ => return argv,
    };
    if inner.is_empty() {
        argv
    } else {
        inner_command(inner)
    }
}

/// `args` after the leading options; `with_value` take the next word.
fn skip_options<'a>(args: &'a [String], with_value: &[&str]) -> &'a [String] {
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--" {
            i += 1;
            break;
        }
        if !a.starts_with('-') || a == "-" {
            break;
        }
        i += if with_value.contains(&a.as_str()) {
            2
        } else {
            1
        };
    }
    args.get(i..).unwrap_or_default()
}

/// Git's global options and its subcommand (`git -C dir push` is a push).
fn git_split(args: &[String]) -> (&[String], Option<&str>) {
    let mut i = 0;
    while let Some(a) = args.get(i) {
        match a.as_str() {
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--config-env" => i += 2,
            s if s.starts_with('-') => i += 1,
            s => return (&args[..i], Some(s)),
        }
    }
    (args, None)
}

/// The fixed "always ask" list (A-08), through wrappers. An empty `argv` asks too.
fn always_asks(argv: &[String]) -> bool {
    let argv = inner_command(argv);
    let Some(prog) = program(argv) else {
        return true;
    };
    let args = &argv[1..];
    let has = |w: &str| args.iter().any(|a| a == w);
    match prog.as_str() {
        "rm" => true,
        "git" => match git_split(args).1 {
            // `config` can set `core.hooksPath`, `core.fsmonitor`, `core.sshCommand` (A-06).
            Some("push" | "clean" | "config") => true,
            Some("reset") => has("--hard"),
            _ => false,
        },
        "chmod" => args.iter().any(|a| {
            a == "--recursive" || (a.starts_with('-') && !a.starts_with("--") && a.contains('R'))
        }),
        // Anywhere in the arguments: `pnpm --filter web add x` adds too.
        p if ALWAYS_ASK_INSTALLERS.contains(&p) => {
            ["install", "i", "add", "ci"].iter().any(|w| has(w))
                // `yarn` alone installs too.
                || (p == "yarn" && args.iter().all(|a| a.starts_with('-')))
        }
        _ => false,
    }
}

/// Interpreters and trampolines (A-12), through wrappers.
fn is_trampoline(argv: &[String]) -> bool {
    let argv = inner_command(argv);
    let Some(prog) = program(argv) else {
        return true;
    };
    let args = &argv[1..];
    let has = |w: &str| args.iter().any(|a| a == w);
    if TRAMPOLINE_SUBCOMMANDS
        .iter()
        .any(|(p, sub)| *p == prog && has(sub))
    {
        return true;
    }
    match prog.as_str() {
        p if TRAMPOLINES.contains(&p) || p.starts_with("python") => true,
        // GNU sed's `e` command and `s///e` run commands; `--sandbox` turns them off.
        "sed" => !has("--sandbox"),
        "find" => args
            .iter()
            .any(|a| matches!(a.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir")),
        // Global options only: `git log -c` is a diff format, not a config override.
        "git" => git_split(args)
            .0
            .iter()
            .any(|a| a == "-c" || a.starts_with("--config-env") || a.starts_with("--exec-path")),
        _ => false,
    }
}

/// `argv` starts with `prefix`, word by word (the program by its exact word:
/// `git` does not match `/tmp/git`).
fn starts_with_words<S: AsRef<str>>(argv: &[String], prefix: &[S]) -> bool {
    !prefix.is_empty()
        && argv.len() >= prefix.len()
        && argv.iter().zip(prefix).all(|(a, p)| a == p.as_ref())
}

fn always_folder(rules: &AgentRules, action: ApprovalAction, path: &Path) -> bool {
    rules
        .always
        .iter()
        .any(|r| r.action == action && within(path, Path::new(&r.scope)))
}

fn always_command(rules: &AgentRules, action: ApprovalAction, argv: &[String]) -> bool {
    rules.always.iter().any(|r| {
        r.action == action
            && starts_with_words(argv, &r.scope.split_whitespace().collect::<Vec<_>>())
            && check_pattern(&r.scope).is_ok()
    })
}

/// "Sempre" for a file: its own folder, never a root nor a folder that holds
/// a denied path (the home folder holds `~/.ssh`), A-12.
fn folder_scope(rules: &AgentRules, path: &Path) -> Option<String> {
    let folder = path.parent()?;
    if folder.parent().is_none() || rules.deny.iter().any(|d| within(d, folder)) {
        return None;
    }
    Some(folder.to_string_lossy().into_owned())
}

/// "Sempre" for a command: the program, its options and its subcommand
/// (`pnpm test`, `git -C web status`); one word only if [`check_pattern`]
/// allows it (`ls`).
fn command_scope(argv: &[String]) -> Option<String> {
    let args = argv.get(1..)?;
    let options = match program(argv)?.as_str() {
        "git" => git_split(args).0.len(),
        _ => args.iter().take_while(|a| a.starts_with('-')).count(),
    };
    let n = (2 + options).min(argv.len());
    let words = argv.get(..n)?;
    if words
        .iter()
        .any(|w| w.is_empty() || w.contains(char::is_whitespace))
    {
        return None;
    }
    let scope = words.join(" ");
    check_pattern(&scope).ok().map(|()| scope)
}

fn reasons<const N: usize>(list: [(bool, RiskReason); N]) -> Vec<RiskReason> {
    list.into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, r)| r)
        .collect()
}

fn ask(action: ApprovalAction, reasons: Vec<RiskReason>, always_scope: Option<String>) -> Decision {
    let high = reasons.iter().any(|r| {
        matches!(
            r,
            RiskReason::Outside | RiskReason::Network | RiskReason::Taint | RiskReason::Protected
        )
    });
    let risk = if high {
        RiskLevel::High
    } else if reasons.is_empty() {
        RiskLevel::Low
    } else {
        RiskLevel::Medium
    };
    Decision::Ask {
        action,
        risk,
        reasons,
        always_scope,
    }
}

// The table uses Unix paths.
#[cfg(all(test, unix))]
mod tests;

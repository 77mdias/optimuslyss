//! The order of [`decide`], one table row per step (plan §1 (b1)). Unix paths.

use super::*;

const OFF: ApprovalPolicy = ApprovalPolicy {
    delete: false,
    write_outside: false,
    exec_unlisted: false,
    exec_network: false,
};

/// Home `/home/u`, instance `/inst`, agent `a`, project `/home/u/proj` (rw)
/// with `/home/u/proj/vendor` read-only; everything auto-approved.
fn rules() -> AgentRules {
    AgentRules {
        work_dir: "/inst/agents/a/work".into(),
        folders: vec![
            FolderRule {
                path: "/home/u/proj".into(),
                read: true,
                write: true,
            },
            FolderRule {
                path: "/home/u/proj/vendor".into(),
                read: true,
                write: false,
            },
        ],
        deny: default_deny(Path::new("/home/u"), Path::new("/inst")),
        exec_enabled: true,
        exec_allow: vec![words("git status"), words("cargo test"), words("python3")],
        confirm: OFF,
        always: vec![],
        exec_always_asks: false,
    }
}

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_owned).collect()
}

const CLEAN: TaskState = TaskState {
    tainted: false,
    denials: 0,
};
const TAINTED: TaskState = TaskState {
    tainted: true,
    denials: 0,
};

fn read(r: &AgentRules, p: &str) -> Decision {
    decide(r, &Request::Read { path: Path::new(p) }, CLEAN)
}

fn write(r: &AgentRules, p: &str, task: TaskState) -> Decision {
    let req = Request::Write {
        path: Path::new(p),
        exists: false,
    };
    decide(r, &req, task)
}

fn exec(r: &AgentRules, cmd: &str, network: bool, task: TaskState) -> Decision {
    let argv = words(cmd);
    let req = Request::Exec {
        argv: &argv,
        cwd: Path::new("/home/u/proj"),
        network,
        shell_syntax: false,
    };
    decide(r, &req, task)
}

fn action(d: &Decision) -> Option<ApprovalAction> {
    match d {
        Decision::Ask { action, .. } => Some(*action),
        _ => None,
    }
}

const DENY_FORBIDDEN: Decision = Decision::Deny(DenyReason::ForbiddenPath);
const DENY_OUTSIDE: Decision = Decision::Deny(DenyReason::OutsideGrants);

#[test]
fn deny_list_wins_over_grants_and_keeps_only_own_work() {
    let mut r = rules();
    r.folders.push(FolderRule {
        path: "/home/u".into(),
        read: true,
        write: true,
    });
    assert_eq!(read(&r, "/home/u/.ssh/id_ed25519"), DENY_FORBIDDEN);
    assert_eq!(
        read(&r, "/home/u/.claude/.credentials.json"),
        DENY_FORBIDDEN
    );
    assert_eq!(read(&r, "/home/u/.docker/config.json"), DENY_FORBIDDEN);
    assert_eq!(read(&r, "/home/u/notes.txt"), Decision::Allow);
    assert_eq!(read(&r, "/inst/agents/a/work/x"), Decision::Allow);
    assert_eq!(read(&r, "/inst/data/oly.db"), DENY_FORBIDDEN);
    assert_eq!(read(&r, "/inst/agents/a/AGENTS.md"), DENY_FORBIDDEN);
    assert_eq!(read(&r, "/inst/agents/b/work/x"), DENY_FORBIDDEN);
}

#[test]
fn most_specific_folder_decides_and_matches_by_component() {
    let r = rules();
    assert_eq!(write(&r, "/home/u/proj/src/a.rs", CLEAN), Decision::Allow);
    assert_eq!(read(&r, "/home/u/proj/vendor/lib.rs"), Decision::Allow);
    assert_eq!(write(&r, "/home/u/proj/vendor/lib.rs", CLEAN), DENY_OUTSIDE);
    assert_eq!(read(&r, "/home/u/project2/a"), DENY_OUTSIDE);
    assert_eq!(read(&r, "/etc/passwd"), DENY_OUTSIDE);
}

#[test]
fn unresolved_paths_fail_closed() {
    let r = rules();
    assert_eq!(read(&r, "/home/u/proj/../.ssh/id"), DENY_OUTSIDE);
    assert_eq!(
        read(&r, "/inst/agents/a/work/../../../data/oly.db"),
        DENY_OUTSIDE
    );
    assert_eq!(read(&r, "proj/a"), DENY_OUTSIDE);
}

#[test]
fn exec_needs_the_switch_and_a_writable_cwd() {
    let mut r = rules();
    let argv = words("git status");
    let at = |cwd| Request::Exec {
        argv: &argv,
        cwd: Path::new(cwd),
        network: false,
        shell_syntax: false,
    };
    assert_eq!(decide(&r, &at("/home/u/proj"), CLEAN), Decision::Allow);
    assert_eq!(decide(&r, &at("/home/u/proj/vendor"), CLEAN), DENY_OUTSIDE);
    assert_eq!(decide(&r, &at("/home/u/.ssh"), CLEAN), DENY_FORBIDDEN);
    r.exec_enabled = false;
    assert_eq!(
        decide(&r, &at("/home/u/proj"), CLEAN),
        Decision::Deny(DenyReason::ExecDisabled)
    );
}

#[test]
fn protected_paths_ask_even_with_auto_approval() {
    let r = rules();
    for p in [
        "/home/u/proj/.git/hooks/pre-commit",
        "/home/u/proj/.git/config",
        "/home/u/proj/.git/modules/sub/hooks/post-checkout",
        "/home/u/proj/.git/commondir",
        "/home/u/proj/.git/objects/ab",
        "/home/u/proj/sub/.git",
        "/home/u/proj/.envrc",
        "/home/u/proj/.vscode/tasks.json",
        "/home/u/proj/.mcp.json",
        "/home/u/proj/.claude/settings.json",
        "/home/u/proj/.codex/config.toml",
        "/home/u/proj/sub/AGENTS.md",
        "/home/u/proj/CLAUDE.md",
        "/home/u/proj/web/package.json",
        "/inst/agents/a/work/.git/hooks/pre-push",
    ] {
        let d = write(&r, p, CLEAN);
        assert_eq!(action(&d), Some(ApprovalAction::WriteProtected), "{p}");
        assert!(matches!(
            d,
            Decision::Ask {
                always_scope: None,
                risk: RiskLevel::High,
                ..
            }
        ));
    }
    assert_eq!(
        write(&r, "/home/u/proj/.github/workflows/ci.yml", CLEAN),
        Decision::Allow
    );
}

#[test]
fn shell_syntax_always_ask_list_and_platform_ask_even_when_listed() {
    let r = rules();
    let argv = words("git status");
    let req = Request::Exec {
        argv: &argv,
        cwd: Path::new("/home/u/proj"),
        network: false,
        shell_syntax: true,
    };
    assert_eq!(
        action(&decide(&r, &req, CLEAN)),
        Some(ApprovalAction::ExecUnlisted)
    );

    let mut listed = rules();
    for cmd in [
        "rm -rf build",
        "/bin/rm x",
        "git push origin main",
        "git -C sub push",
        "git reset HEAD~1 --hard",
        "git clean -fdx",
        "chmod -R 777 .",
        "chmod -vR 777 .",
        "npm install",
        "pnpm add left-pad",
        "pip install x",
        "cargo install ripgrep",
        // Interpreters and trampolines (A-12), even when listed.
        "python3 x.py",
        "bash -c true",
        "/usr/bin/env x",
        "xargs rm",
        "find . -exec rm {} ;",
        "git -c core.hooksPath=x status",
        "sudo true",
    ] {
        listed.exec_allow.push(words(cmd));
        let d = exec(&listed, cmd, false, CLEAN);
        assert!(
            matches!(
                d,
                Decision::Ask {
                    always_scope: None,
                    ..
                }
            ),
            "{cmd}: {d:?}"
        );
    }
    assert_eq!(exec(&r, "git status -s", false, CLEAN), Decision::Allow);
    assert_eq!(exec(&r, "git log -c", false, CLEAN), Decision::Allow);

    let mut win = rules();
    win.exec_always_asks = true;
    let d = exec(&win, "git status", false, CLEAN);
    assert!(
        matches!(
            d,
            Decision::Ask {
                always_scope: None,
                ..
            }
        ),
        "{d:?}"
    );
}

/// A-01: after outside content, every risky action asks, and "Sempre" is not offered.
#[test]
fn taint_turns_auto_approved_actions_into_asks() {
    let mut r = rules();
    r.always = vec![AlwaysRule {
        action: ApprovalAction::ExecUnlisted,
        scope: "cargo build".into(),
    }];
    let delete = Request::Delete {
        path: Path::new("/inst/agents/a/work/x"),
    };
    let mcp = |ro| Request::McpTool {
        server: "gh",
        tool: "create_issue",
        user_read_only: ro,
    };
    // Clean task: all of these run without asking.
    assert_eq!(exec(&r, "git status", false, CLEAN), Decision::Allow);
    assert_eq!(exec(&r, "cargo build", false, CLEAN), Decision::Allow);
    assert_eq!(decide(&r, &delete, CLEAN), Decision::Allow);
    assert_eq!(write(&r, "/home/u/proj/a", CLEAN), Decision::Allow);
    assert_eq!(decide(&r, &mcp(false), CLEAN), Decision::Allow);

    let tainted = [
        exec(&r, "git status", false, TAINTED),
        exec(&r, "cargo build", false, TAINTED),
        decide(&r, &delete, TAINTED),
        write(&r, "/home/u/proj/a", TAINTED),
        decide(&r, &mcp(false), TAINTED),
    ];
    for d in tainted {
        let Decision::Ask {
            risk,
            reasons,
            always_scope,
            ..
        } = &d
        else {
            panic!("{d:?}")
        };
        assert_eq!(*risk, RiskLevel::High);
        assert!(reasons.contains(&RiskReason::Taint));
        assert_eq!(*always_scope, None);
    }
    assert_eq!(decide(&r, &mcp(true), TAINTED), Decision::Allow);
    assert_eq!(write(&r, "/inst/agents/a/work/a", TAINTED), Decision::Allow);
}

#[test]
fn confirm_asks_with_the_narrowest_scope_and_always_rules_answer() {
    let mut r = rules();
    r.confirm = ApprovalPolicy::default();

    let d = write(&r, "/home/u/proj/src/a.rs", CLEAN);
    assert_eq!(
        d,
        Decision::Ask {
            action: ApprovalAction::WriteOutside,
            risk: RiskLevel::High,
            reasons: vec![RiskReason::Outside],
            always_scope: Some("/home/u/proj/src".into()),
        }
    );
    assert_eq!(write(&r, "/inst/agents/a/work/a", CLEAN), Decision::Allow);
    let d = exec(&r, "cargo build --release", false, CLEAN);
    assert_eq!(
        d,
        Decision::Ask {
            action: ApprovalAction::ExecUnlisted,
            risk: RiskLevel::Medium,
            reasons: vec![RiskReason::Unlisted],
            always_scope: Some("cargo build".into()),
        }
    );
    assert_eq!(exec(&r, "cargo test", false, CLEAN), Decision::Allow);
    let d = exec(&r, "cargo test", true, CLEAN);
    assert_eq!(action(&d), Some(ApprovalAction::ExecNetwork));
    assert!(matches!(
        d,
        Decision::Ask {
            risk: RiskLevel::High,
            ..
        }
    ));
    let delete = Request::Delete {
        path: Path::new("/inst/agents/a/work/x"),
    };
    assert!(matches!(
        decide(&r, &delete, CLEAN),
        Decision::Ask {
            risk: RiskLevel::Medium,
            ..
        }
    ));

    r.always = vec![
        AlwaysRule {
            action: ApprovalAction::WriteOutside,
            scope: "/home/u/proj/src".into(),
        },
        AlwaysRule {
            action: ApprovalAction::ExecNetwork,
            scope: "cargo build".into(),
        },
    ];
    assert_eq!(write(&r, "/home/u/proj/src/b.rs", CLEAN), Decision::Allow);
    assert_eq!(
        action(&write(&r, "/home/u/proj/b.rs", CLEAN)),
        Some(ApprovalAction::WriteOutside)
    );
    assert_eq!(
        exec(&r, "cargo build --release", true, CLEAN),
        Decision::Allow
    );
}

#[test]
fn always_is_never_offered_for_home_or_root() {
    let mut r = rules();
    r.confirm = ApprovalPolicy::default();
    r.folders.push(FolderRule {
        path: "/home/u".into(),
        read: true,
        write: true,
    });
    r.folders.push(FolderRule {
        path: "/".into(),
        read: true,
        write: true,
    });
    for p in ["/home/u/notes.txt", "/top.txt", "/home/x.txt"] {
        let d = write(&r, p, CLEAN);
        assert!(
            matches!(
                d,
                Decision::Ask {
                    always_scope: None,
                    ..
                }
            ),
            "{p}: {d:?}"
        );
    }
}

#[test]
fn twentieth_denial_is_policy_abuse() {
    let r = rules();
    let at = |denials| {
        let task = TaskState {
            tainted: false,
            denials,
        };
        let req = Request::Read {
            path: Path::new("/etc/shadow"),
        };
        let ok = Request::Read {
            path: Path::new("/home/u/proj/a"),
        };
        (decide(&r, &req, task), decide(&r, &ok, task))
    };
    assert_eq!(at(18), (DENY_OUTSIDE, Decision::Allow));
    assert_eq!(
        at(19),
        (Decision::Deny(DenyReason::PolicyAbuse), Decision::Allow)
    );
    assert_eq!(at(20).1, Decision::Deny(DenyReason::PolicyAbuse));
}

#[test]
fn broad_patterns_are_refused() {
    for p in [
        "",
        "  ",
        "*",
        "git *",
        "git status?",
        "bash -c",
        "sh",
        "env x",
        "python3 x.py",
        "npx",
        "rm",
        "git push",
        "sudo apt",
        "xargs",
        "git -c x=y status",
    ] {
        assert_eq!(check_pattern(p), Err(PatternTooBroad), "{p:?}");
    }
    for p in ["git status", "cargo test", "pnpm test", "ls", "find ."] {
        assert_eq!(check_pattern(p), Ok(()), "{p:?}");
    }
}

/// Review of PR #41: wrappers hid the always-ask list, and more interpreters.
#[test]
fn wrappers_are_unwrapped_and_interpreters_ask() {
    let mut r = rules();
    for cmd in [
        "nice rm -rf proj",
        "nice -n 5 rm x",
        "timeout 9 git push --force",
        "timeout -s KILL 9 nice -10 git clean -fdx",
        "stdbuf -o L rm x",
        "nohup rm x",
        "busybox rm -rf x",
        "busybox sh -c true",
        "timeout 5 bash -c true",
        "perl -e 1",
        "ruby -e 1",
        "awk BEGIN{}",
        "sed -n 1p f",
        "make",
        "make test",
        "py x.py",
        "ipython",
        "pnpm dlx x",
        "pnpm --filter web exec rm",
        "pnpm --filter web add x",
        "uv run x",
        "go run .",
        "npm exec x",
        "git config core.fsmonitor x",
        "git submodule foreach rm",
    ] {
        r.exec_allow.push(words(cmd));
        let d = exec(&r, cmd, false, CLEAN);
        assert!(
            matches!(
                d,
                Decision::Ask {
                    always_scope: None,
                    ..
                }
            ),
            "{cmd}: {d:?}"
        );
    }
    assert_eq!(
        exec(&r, "sed --sandbox -n 1p f", false, CLEAN),
        Decision::Allow
    );
    assert_eq!(
        exec(&r, "timeout 5 cargo test", false, CLEAN),
        Decision::Allow
    );
}

#[test]
fn always_scope_keeps_options_and_never_is_one_broad_word() {
    let mut r = rules();
    r.confirm = ApprovalPolicy::default();
    let scope = |cmd| match exec(&r, cmd, false, CLEAN) {
        Decision::Ask { always_scope, .. } => always_scope,
        d => panic!("{cmd}: {d:?}"),
    };
    assert_eq!(scope("git -C p status"), Some("git -C p status".into()));
    assert_eq!(scope("cargo -v build"), Some("cargo -v build".into()));
    assert_eq!(scope("ls -la"), Some("ls -la".into()));
    assert_eq!(scope("timeout 5 cargo build"), None);
    for p in [
        "git",
        "sed",
        "awk",
        "perl",
        "make",
        "cargo",
        "timeout 5",
        "nice cargo",
        // `rg --pre <cmd>` runs a program.
        "rg",
    ] {
        assert_eq!(check_pattern(p), Err(PatternTooBroad), "{p:?}");
    }
    // A broad pattern saved earlier no longer auto-runs.
    r.confirm = OFF;
    r.confirm.exec_unlisted = true;
    r.exec_allow = vec![words("git")];
    assert!(matches!(
        exec(&r, "git status", false, CLEAN),
        Decision::Ask { .. }
    ));
}

#[test]
fn more_protected_and_denied_paths() {
    let r = rules();
    for p in [
        "/home/u/proj/.husky/pre-commit",
        "/home/u/proj/.githooks/pre-push",
        "/home/u/proj/.gemini/settings.json",
        "/home/u/proj/GEMINI.md",
        "/home/u/proj/.opencode/x",
        "/home/u/proj/.cursor/rules",
        "/home/u/proj/.yarnrc.yml",
        "/home/u/proj/.npmrc",
    ] {
        assert_eq!(
            action(&write(&r, p, CLEAN)),
            Some(ApprovalAction::WriteProtected),
            "{p}"
        );
    }
    let mut r = rules();
    r.folders.push(FolderRule {
        path: "/home/u".into(),
        read: true,
        write: true,
    });
    for p in [
        "/home/u/.config/git/credentials",
        "/home/u/.config/containers/auth.json",
        "/home/u/.local/share/kwalletd/kdewallet.kwl",
    ] {
        assert_eq!(read(&r, p), DENY_FORBIDDEN, "{p}");
    }
}

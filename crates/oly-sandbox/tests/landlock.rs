#![cfg(target_os = "linux")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use oly_sandbox::landlock::{Level, Policy, apply, level};

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("landlock-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("allowed")).unwrap();
    fs::create_dir_all(dir.join("outside")).unwrap();
    fs::write(dir.join("outside/secret"), "x").unwrap();
    dir
}

fn shell_policy(allowed: PathBuf) -> Policy {
    Policy {
        read_exec: ["/usr", "/bin", "/lib", "/lib64", "/etc"]
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        read_write: vec![allowed, "/dev/null".into()],
        tcp: None,
    }
}

/// Skips (passes) on kernels or containers without Landlock, so CI on such a
/// runner does not fail; the skip is printed.
fn landlock_or_skip() -> bool {
    let ok = level(&Policy::default()) != Level::Unavailable;
    if !ok {
        eprintln!("SKIP: landlock unavailable on this kernel");
    }
    ok
}

#[test]
fn child_can_write_inside_but_not_outside() {
    if !landlock_or_skip() {
        return;
    }
    let dir = scratch("write");
    let (allowed, outside) = (dir.join("allowed"), dir.join("outside"));
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(format!(
        "echo ok > {a}/f || exit 10; echo no > {o}/f && exit 11; \
         cat {o}/secret && exit 12; mkdir {o}/d && exit 13; exit 0",
        a = allowed.display(),
        o = outside.display()
    ));
    apply(&mut cmd, &shell_policy(allowed.clone())).unwrap();
    let status = cmd.status().unwrap();
    assert_eq!(
        status.code(),
        Some(0),
        "shell exit code tells which step broke"
    );
    assert_eq!(fs::read_to_string(allowed.join("f")).unwrap(), "ok\n");
    assert!(!outside.join("f").exists());
    assert!(!outside.join("d").exists());
}

#[test]
fn grandchildren_inherit_the_restriction() {
    if !landlock_or_skip() {
        return;
    }
    let dir = scratch("inherit");
    let (allowed, outside) = (dir.join("allowed"), dir.join("outside"));
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c")
        .arg(format!("sh -c 'touch {}/f' ", outside.display()));
    apply(&mut cmd, &shell_policy(allowed)).unwrap();
    assert!(!cmd.status().unwrap().success());
    assert!(!outside.join("f").exists());
}

#[test]
fn every_spawn_of_the_command_is_restricted() {
    if !landlock_or_skip() {
        return;
    }
    let dir = scratch("twice");
    let outside = dir.join("outside");
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(format!("touch {}/f", outside.display()));
    apply(&mut cmd, &shell_policy(dir.join("allowed"))).unwrap();
    assert!(!cmd.status().unwrap().success());
    assert!(!cmd.status().unwrap().success());
    assert!(!outside.join("f").exists());
}

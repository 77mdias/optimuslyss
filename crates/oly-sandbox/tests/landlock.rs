#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;

use oly_sandbox::landlock::{Policy, apply, level};
use oly_sandbox::{Gap, Level};

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("landlock-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("allowed")).unwrap();
    fs::create_dir_all(dir.join("outside")).unwrap();
    fs::write(dir.join("outside/secret"), "x").unwrap();
    dir
}

fn shell_policy(allowed: &Path) -> Policy {
    Policy {
        read_exec: ["/usr", "/bin", "/lib", "/lib64", "/etc", "/proc"]
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        read_write: vec![allowed.to_owned(), "/dev/null".into()],
        ..Policy::default()
    }
}

/// Minimum level the environment demands: `OLY_REQUIRE_LANDLOCK=full` (local,
/// kernel >= 7.1) or `partial` (CI; `1` and a set `CI` also mean partial).
fn required_level() -> Level {
    match std::env::var("OLY_REQUIRE_LANDLOCK").as_deref() {
        Ok("full") => Level::Full,
        Ok("partial") | Ok("1") => Level::Partial,
        _ if std::env::var_os("CI").is_some() => Level::Partial,
        _ => Level::Unavailable,
    }
}

/// Skips a test that needs more than the kernel gives, unless the environment
/// requires that level. Skips are printed (run with `--show-output` to see them).
fn landlock_or_skip(needed: Level) -> bool {
    let got = level();
    if got >= needed {
        return true;
    }
    assert!(
        got >= required_level().min(needed),
        "landlock level {got:?} is below OLY_REQUIRE_LANDLOCK ({:?})",
        required_level()
    );
    println!("SKIP: landlock level {got:?} < {needed:?}");
    false
}

fn sh(script: String, policy: &Policy) -> std::process::ExitStatus {
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(script);
    apply(&mut cmd, policy, Level::Partial).unwrap();
    cmd.status().unwrap()
}

#[test]
fn child_can_write_inside_but_not_outside() {
    if !landlock_or_skip(Level::Partial) {
        return;
    }
    let dir = scratch("write");
    let (allowed, outside) = (dir.join("allowed"), dir.join("outside"));
    let status = sh(
        format!(
            "echo ok > {a}/f || exit 10; echo no > {o}/f && exit 11; \
             cat {o}/secret && exit 12; mkdir {o}/d && exit 13; exit 0",
            a = allowed.display(),
            o = outside.display()
        ),
        &shell_policy(&allowed),
    );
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
    if !landlock_or_skip(Level::Partial) {
        return;
    }
    let dir = scratch("inherit");
    let (allowed, outside) = (dir.join("allowed"), dir.join("outside"));
    let status = sh(
        format!("sh -c 'touch {}/f' ", outside.display()),
        &shell_policy(&allowed),
    );
    assert!(!status.success());
    assert!(!outside.join("f").exists());
}

#[test]
fn every_spawn_of_the_command_is_restricted() {
    if !landlock_or_skip(Level::Partial) {
        return;
    }
    let dir = scratch("twice");
    let outside = dir.join("outside");
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(format!("touch {}/f", outside.display()));
    apply(
        &mut cmd,
        &shell_policy(&dir.join("allowed")),
        Level::Partial,
    )
    .unwrap();
    assert!(!cmd.status().unwrap().success());
    assert!(!cmd.status().unwrap().success());
    assert!(!outside.join("f").exists());
}

#[test]
fn environment_is_cleared_and_child_leads_a_new_session() {
    if !landlock_or_skip(Level::Partial) {
        return;
    }
    // Cargo sets CARGO_MANIFEST_DIR for the test process; it is not allowlisted.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let dir = scratch("env");
    let status = sh(
        r#"test -z "$CARGO_MANIFEST_DIR" || exit 10; test -n "$PATH" || exit 11; \
           test "$(cut -d' ' -f6 /proc/$$/stat)" = "$$" || exit 12"#
            .into(),
        &shell_policy(&dir.join("allowed")),
    );
    assert_eq!(
        status.code(),
        Some(0),
        "10: env leaked, 11: PATH lost, 12: no setsid"
    );
}

#[test]
fn min_level_above_kernel_is_refused() {
    if level() == Level::Full {
        return; // nothing above Full to ask for
    }
    let mut cmd = Command::new("/bin/true");
    assert!(apply(&mut cmd, &Policy::default(), Level::Full).is_err());
}

#[test]
fn known_gap_caps_the_returned_level() {
    if !landlock_or_skip(Level::Partial) {
        return;
    }
    let policy = Policy {
        gaps: vec![Gap::WritableConfigRoot],
        ..Policy::default()
    };
    let mut cmd = Command::new("/bin/true");
    assert_eq!(
        apply(&mut cmd, &policy, Level::Partial).unwrap(),
        Level::Partial
    );
    assert!(apply(&mut cmd, &policy, Level::Full).is_err());
}

/// Child side of `pathname_unix_socket_outside_is_denied`: connects to the
/// socket named by `OLY_TEST_CONNECT` and exits 0 on success, 3 on failure.
#[test]
fn unix_client_helper() {
    if let Some(path) = std::env::var_os("OLY_TEST_CONNECT") {
        std::process::exit(if UnixStream::connect(path).is_ok() {
            0
        } else {
            3
        });
    }
}

#[test]
fn pathname_unix_socket_outside_is_denied() {
    // Needs ResolveUnix (ABI 9); on older kernels this escape stays open (Partial).
    if !landlock_or_skip(Level::Full) {
        return;
    }
    // Socket paths are limited to 108 bytes: use a short temp dir.
    let dir = std::env::temp_dir().join(format!("oly-unix-{}", std::process::id()));
    let (allowed, outside) = (dir.join("allowed"), dir.join("outside"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&allowed).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let _out = UnixListener::bind(outside.join("sock")).unwrap();
    let _ins = UnixListener::bind(allowed.join("sock")).unwrap();
    let exe = std::env::current_exe().unwrap();
    let mut policy = shell_policy(&allowed);
    policy.read_exec.push(exe.parent().unwrap().to_owned());

    let connect = |sock: PathBuf| {
        let mut cmd = Command::new(&exe);
        cmd.args(["--exact", "unix_client_helper", "--quiet"]);
        apply(&mut cmd, &policy, Level::Full).unwrap();
        cmd.env("OLY_TEST_CONNECT", sock);
        cmd.status().unwrap().code()
    };
    assert_eq!(
        connect(allowed.join("sock")),
        Some(0),
        "control: inside works"
    );
    let denied = connect(outside.join("sock"));
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(denied, Some(3), "outside must be denied");
}

/// A granted folder swapped for a link to somewhere else gives no access there.
#[test]
fn a_granted_folder_swapped_for_a_link_gives_nothing() {
    if !landlock_or_skip(Level::Partial) {
        return;
    }
    let dir = scratch("swap");
    let (granted, outside) = (dir.join("allowed/sub"), dir.join("outside"));
    std::os::unix::fs::symlink(&outside, &granted).unwrap();
    let script = || format!("cat {}/secret", outside.display());
    assert!(!sh(script(), &shell_policy(&granted)).success(), "write");
    let read_only = Policy {
        read_only: vec![granted],
        ..shell_policy(&dir.join("allowed"))
    };
    assert!(!sh(script(), &read_only).success(), "read");
    let real = Policy {
        read_only: vec![outside.clone()],
        ..shell_policy(&dir.join("allowed"))
    };
    assert!(sh(script(), &real).success(), "the real path still works");
}

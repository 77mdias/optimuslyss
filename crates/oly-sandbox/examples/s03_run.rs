//! Spike S-03: run a command under a Landlock policy.
//!
//! ```sh
//! cargo run -p oly-sandbox --example s03_run -- \
//!     --rx /usr --rx /etc --rw "$PWD/work" [--unix DIR] [--env NAME] \
//!     [--tcp-connect 443] [--tcp-bind 0] -- cmd args...
//! ```
//!
//! The child gets a clean environment (BASE_ENV + `--env` names) and a new session.
//! Prints the kernel status and the level to stderr, then exits with the child's code.

#[cfg(target_os = "linux")]
fn main() {
    use oly_sandbox::Level;
    use oly_sandbox::landlock::{Policy, TcpAllow, apply, kernel_status};
    use std::process::{Command, exit};

    let mut args = std::env::args().skip(1);
    let mut policy = Policy::default();
    let mut cmd = Vec::new();
    while let Some(a) = args.next() {
        let mut port = || -> u16 {
            let v = args.next().expect("missing port");
            v.parse().expect("bad port")
        };
        match a.as_str() {
            "--rx" => policy
                .read_exec
                .push(args.next().expect("missing path").into()),
            "--rw" => policy
                .read_write
                .push(args.next().expect("missing path").into()),
            "--unix" => policy
                .unix_connect
                .push(args.next().expect("missing path").into()),
            "--env" => policy.env.push(args.next().expect("missing name")),
            "--tcp-connect" => {
                let p = port();
                policy
                    .tcp
                    .get_or_insert_with(TcpAllow::default)
                    .connect
                    .push(p);
            }
            "--tcp-bind" => {
                let p = port();
                policy
                    .tcp
                    .get_or_insert_with(TcpAllow::default)
                    .bind
                    .push(p);
            }
            "--tcp-deny" => {
                policy.tcp.get_or_insert_with(TcpAllow::default);
            }
            "--" => {
                cmd.extend(args.by_ref());
            }
            other => panic!("unknown argument {other}"),
        }
    }
    let (prog, rest) = cmd.split_first().expect("missing command after --");
    eprintln!("[s03] kernel: {:?}", kernel_status());
    let mut child = Command::new(prog);
    child.args(rest);
    match apply(&mut child, &policy, Level::Partial) {
        Ok(level) => eprintln!("[s03] level: {level:?}"),
        Err(e) => {
            eprintln!("[s03] {e}");
            exit(2);
        }
    }
    let status = child.status().unwrap_or_else(|e| {
        eprintln!("[s03] spawn failed: {e}");
        exit(2)
    });
    exit(status.code().unwrap_or(128));
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Landlock is Linux only");
}

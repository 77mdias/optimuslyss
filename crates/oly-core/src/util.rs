//! Ids, timestamps and the process hardening every host runs first.

use std::time::{SystemTime, UNIX_EPOCH};

/// `<prefix>_<ULID>`: 48-bit milliseconds + 80 random bits, Crockford base32.
pub fn new_id(prefix: &str) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        & ((1 << 48) - 1);
    let mut rand = [0u8; 16];
    getrandom::fill(&mut rand[6..]).expect("OS random source");
    let mut n = (ms << 80) | u128::from_be_bytes(rand);
    let mut out = [0u8; 26];
    for c in out.iter_mut().rev() {
        *c = ALPHABET[(n & 31) as usize];
        n >>= 5;
    }
    format!(
        "{prefix}_{}",
        std::str::from_utf8(&out).expect("ascii alphabet")
    )
}

/// UTC, ISO-8601 with milliseconds (`2026-12-16T13:05:09.042Z`).
pub fn iso(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs();
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // Civil date from days since 1970-01-01 (H. Hinnant, `civil_from_days`).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        d.subsec_millis()
    )
}

pub fn now_iso() -> String {
    iso(SystemTime::now())
}

/// Call first thing in `main`, before any thread or file: new files are private
/// to the user (`umask 077`, req. 21) and the process cannot be dumped or
/// ptrace-attached by other processes of the same user (`PR_SET_DUMPABLE 0`, req. 25).
/// Runs before the logger exists: a failure is logged by [`init_logging`].
pub fn harden_process() {
    #[cfg(unix)]
    {
        rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    }
    #[cfg(target_os = "linux")]
    if rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)
        .is_err()
    {
        DUMPABLE_FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

static DUMPABLE_FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Logs go to stderr through the redactor, and so does a panic message (req. 8).
/// Level from `OLY_LOG` (`info` by default).
pub fn init_logging(redactor: &oly_secrets::Redactor) {
    let r = redactor.clone();
    let filter = tracing_subscriber::EnvFilter::try_from_env("OLY_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(move || r.writer(std::io::stderr()))
        .try_init();
    redactor.install_panic_hook();
    if DUMPABLE_FAILED.load(std::sync::atomic::Ordering::Relaxed) {
        tracing::warn!("could not set PR_SET_DUMPABLE to 0");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Req. 21 and 25: after hardening, new files are 0600 and the process is not dumpable.
    #[cfg(target_os = "linux")]
    #[test]
    fn hardening_sets_umask_and_dumpable() {
        use std::os::unix::fs::PermissionsExt;
        harden_process();
        assert_eq!(
            rustix::process::dumpable_behavior().unwrap(),
            rustix::process::DumpableBehavior::NotDumpable
        );
        let f = std::env::temp_dir().join(new_id("oly-umask"));
        std::fs::write(&f, b"x").unwrap();
        let mode = std::fs::metadata(&f).unwrap().permissions().mode() & 0o777;
        std::fs::remove_file(&f).unwrap();
        assert_eq!(mode, 0o600);
        // A non-dumpable process still recognises its own listener (D6): `/proc/self`
        // is root's now, so the UID must come from elsewhere.
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let owner = oly_providers::socket_owner_of(&oly_providers::BaseUrl::parse(&url).unwrap());
        assert_eq!(owner, oly_providers::SocketOwner::SameUser);
    }

    #[test]
    fn iso_matches_known_instants() {
        assert_eq!(iso(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        // 2024-02-29T23:59:59.123Z (leap day).
        let t = UNIX_EPOCH + Duration::from_millis(1_709_251_199_123);
        assert_eq!(iso(t), "2024-02-29T23:59:59.123Z");
        let t = UNIX_EPOCH + Duration::from_secs(1_797_379_200); // 2026-12-16
        assert_eq!(iso(t), "2026-12-16T00:00:00.000Z");
    }

    #[test]
    fn ids_are_prefixed_sortable_and_unique() {
        let a = new_id("tsk");
        std::thread::sleep(Duration::from_millis(2));
        let b = new_id("tsk");
        assert!(a.starts_with("tsk_") && a.len() == 4 + 26);
        assert!(a < b);
    }
}

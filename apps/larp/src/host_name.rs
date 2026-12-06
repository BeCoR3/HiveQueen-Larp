//! Hive Queen Hardened Security Policy:
//! Process name spoofing via `PEB.Ldr` (`LARP_HOST_NAME`) is permanently disabled in this fork.
//! Mutating PEB loader entries is a process-masquerading technique unnecessary without third-party
//! proxy DLLs and triggers security/EDR alerts.

/// Always `None`: `LARP_HOST_NAME` PEB masquerading is disabled by security policy.
#[allow(dead_code)]
pub fn configured() -> Option<String> {
    if std::env::var("LARP_HOST_NAME").is_ok_and(|v| !v.trim().is_empty()) {
        tracing::warn!("LARP_HOST_NAME ignored: PEB process masquerading is disabled by Hive Queen security policy");
    }
    None
}

/// Validates a plain file name (retained for API compatibility).
#[allow(dead_code)]
pub fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.encode_utf16().count() <= 200
        && name != "."
        && name != ".."
        && !name.chars().any(|c| {
            matches!(
                c,
                '\\' | '/' | ':' | '\0' | '<' | '>' | '"' | '|' | '?' | '*'
            )
        })
}

/// Replaces the file name portion of a UTF-16 path (retained for API compatibility).
#[allow(dead_code)]
pub fn with_file_name(full: &[u16], name: &str) -> Vec<u16> {
    let cut = full
        .iter()
        .rposition(|&c| c == u16::from(b'\\') || c == u16::from(b'/'))
        .map_or(0, |i| i + 1);
    let mut out = full[..cut].to_vec();
    out.extend(name.encode_utf16());
    out
}

/// No-op guard (PEB is never modified).
pub struct Guard {
    name: Option<String>,
}

impl Guard {
    /// Always `None` in Hive Queen hardened builds.
    #[allow(dead_code)]
    pub fn shown_as(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

/// Safe no-op: never modifies `PEB.Ldr`.
pub fn apply() -> Guard {
    let _ = configured();
    Guard { name: None }
}

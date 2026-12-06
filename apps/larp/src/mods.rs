//! Hive Queen Hardened Security Policy (v1.0.0):
//!
//! 1. Automatic third-party `.dll`/`.asi` loading (`mods\`), implicit `winmm.dll` proxy
//!    loading, and ambient `LARP_MFG_UNLOCKER` / `LARP_MFG_UNLOCKER_DLL` loading are
//!    permanently disabled to eliminate silent DLL hijacking and unsigned code execution.
//! 2. Transparent Opt-In MFG Support (for legacy RTX 20/30 GPUs):
//!    Only when the user explicitly opts in via Hive Queen Launcher — providing BOTH an
//!    exact absolute `.dll` path (`HIVEQUEEN_EXPLICIT_MFG_DLL`) AND its pinned 64-char
//!    lowercase SHA-256 digest (`HIVEQUEEN_EXPLICIT_MFG_SHA256`) — will this module verify
//!    the file's SHA-256 digest on disk and load that single verified file using
//!    `LoadLibraryExW(..., LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)`.
//!    Any mismatch, missing hash, or non-absolute path is refused and logged.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

static MFG_LOADED: AtomicBool = AtomicBool::new(false);

/// Returns `true` only if an explicitly opt-in, SHA-256-verified MFG DLL was loaded.
#[allow(dead_code)]
pub fn mfg_loaded() -> bool {
    MFG_LOADED.load(Ordering::Relaxed)
}

/// Transparent opt-in MFG loader gated by explicit absolute path + exact SHA-256 match.
#[allow(dead_code)]
pub fn load_mfg() {
    let raw_path = match std::env::var("HIVEQUEEN_EXPLICIT_MFG_DLL") {
        Ok(v) if !v.trim().is_empty() => v.trim().to_owned(),
        _ => {
            tracing::debug!("mods: explicit MFG opt-in not set (disabled by default)");
            return;
        }
    };
    let expected_sha = match std::env::var("HIVEQUEEN_EXPLICIT_MFG_SHA256") {
        Ok(v) if v.trim().len() == 64 => v.trim().to_ascii_lowercase(),
        _ => {
            tracing::error!(
                "mods: [SECURITY] REFUSED HIVEQUEEN_EXPLICIT_MFG_DLL because HIVEQUEEN_EXPLICIT_MFG_SHA256 is missing or invalid (must be 64 hex chars)"
            );
            return;
        }
    };

    let path = Path::new(&raw_path);
    if !path.is_absolute() || !path.is_file() {
        tracing::error!(
            path = %path.display(),
            "mods: [SECURITY] REFUSED explicit MFG DLL (path must be an existing absolute file)"
        );
        return;
    }

    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            tracing::error!(path = %path.display(), error = %e, "mods: failed to read explicit MFG DLL");
            return;
        }
    };

    let actual_sha = sha256_hex(&bytes);
    if !constant_time_eq(actual_sha.as_bytes(), expected_sha.as_bytes()) {
        tracing::error!(
            path = %path.display(),
            expected = %expected_sha,
            actual = %actual_sha,
            "mods: [SECURITY] REFUSED explicit MFG DLL — SHA-256 mismatch!"
        );
        return;
    }

    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: NUL-terminated absolute path verified against pinned SHA-256; search restricted
    // to the DLL's own directory and System32.
    let handle = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if handle.is_null() {
        let err = std::io::Error::last_os_error();
        tracing::error!(path = %path.display(), %err, "mods: failed to load verified explicit MFG DLL");
    } else {
        MFG_LOADED.store(true, Ordering::Relaxed);
        tracing::info!(
            path = %path.display(),
            sha256 = %actual_sha,
            "mods: loaded user-approved SHA-256-verified MFG DLL"
        );
    }
}

/// Permanently disabled by Hive Queen security policy (no automatic `.dll`/`.asi` scanning).
#[allow(dead_code)]
pub fn load_mods() {
    tracing::debug!("mods: automatic DLL/ASI mod folder scanning is permanently disabled");
}

/// Entry point called at startup: never loads `mods\` or ambient proxies; only loads
/// an explicitly opt-in, SHA-256-verified MFG DLL when configured by Hive Queen Launcher.
pub fn load_all(_host: crate::host_name::Guard) {
    tracing::info!(
        "mods: Hive Queen v1.0.0 hardened mode active (automatic mods/winmm/PEB disabled)"
    );
    load_mfg();
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Minimal FIPS 180-4 SHA-256 implementation (zero external crate dependencies).
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, val) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(val);
        }
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_standard_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}

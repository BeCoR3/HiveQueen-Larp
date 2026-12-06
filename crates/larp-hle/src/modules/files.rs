//! Virtual drives over host folders: on the console, title storage is a
//! drive of its own, and titles build paths on that assumption.
//!
//! Every title import that takes a path is bound here. A path on a virtual
//! drive (`X:\..`, `X:/..`, `X:`, `\\?\X:\..`) is rewritten to the host
//! folder behind it and handed to the host's own function; any other path
//! goes to the host unchanged. A rewritten narrow path goes to the host's
//! wide twin, so host folders outside the ANSI code page work; never to our
//! wide wrapper, which would rewrite the host path a second time when its
//! drive letter is mounted too. Letters are chosen among those the host
//! does not use, so no host drive is hidden.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]
#![allow(clippy::too_many_arguments)]

use std::ffi::{CStr, c_char, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, SetLastError};
use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;

use crate::{HleExport, HleModule, hle_export};

/// The host's own function: what the import would have been bound to.
macro_rules! host {
    ($dll:literal, $name:literal: $ty:ty) => {{
        static ADDRESS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let address = *ADDRESS.get_or_init(|| {
            crate::host::function($dll, $name)
                .unwrap_or_else(|| panic!("the host lacks {}!{}", $dll, $name))
        });
        // SAFETY: the host exports this function with this signature.
        unsafe { std::mem::transmute::<usize, $ty>(address) }
    }};
}
pub(crate) use host;

/// Mounted drives indexed by `letter - b'A'` (`0..26`): host root (UTF-16,
/// no trailing separator except for a bare drive root, no NUL).
static DRIVES: RwLock<[Option<Vec<u16>>; 26]> = RwLock::new([const { None }; 26]);
/// Bitmask of mounted drive letters (`1 << (letter - b'A')`), checked without
/// locking so non-virtual host paths (`C:\...`) take zero locks and zero
/// ANSI-to-UTF-16 conversions.
static MOUNTED_MASK: AtomicU32 = AtomicU32::new(0);

fn drives_read() -> RwLockReadGuard<'static, [Option<Vec<u16>>; 26]> {
    DRIVES.read().unwrap_or_else(|e| e.into_inner())
}

fn drives_write() -> RwLockWriteGuard<'static, [Option<Vec<u16>>; 26]> {
    DRIVES.write().unwrap_or_else(|e| e.into_inner())
}

#[inline]
fn drive_index(letter: u8) -> Option<usize> {
    letter
        .is_ascii_alphabetic()
        .then(|| usize::from(letter.to_ascii_uppercase() - b'A'))
}

#[inline]
fn is_mounted(index: usize) -> bool {
    MOUNTED_MASK.load(Ordering::Acquire) & (1u32 << index) != 0
}

/// Gives the host folder `root` a drive letter (the same one if it already
/// has one): the highest letter neither the host nor another mount uses.
pub fn mount(root: &Path) -> Option<char> {
    let wide = root_wide(root);
    let mut drives = drives_write();
    if let Some(idx) = drives.iter().position(|r| r.as_ref() == Some(&wide)) {
        return Some((b'A' + idx as u8) as char);
    }
    // SAFETY: no arguments.
    let host = unsafe { GetLogicalDrives() };
    let letter = (b'D'..=b'Z').rev().find(|&l| {
        let idx = usize::from(l - b'A');
        host >> idx & 1 == 0 && drives[idx].is_none()
    })?;
    let idx = usize::from(letter - b'A');
    tracing::debug!(drive = %char::from(letter), root = %root.display(), "virtual drive: mounted");
    drives[idx] = Some(wide);
    MOUNTED_MASK.fetch_or(1u32 << idx, Ordering::Release);
    Some(letter.into())
}

/// Gives the host folder `root` a drive letter the console fixes (titles
/// open their package as `G:\..` and temporary files as `T:\..`). A host
/// drive of that letter is hidden from the title.
pub fn mount_at(letter: char, root: &Path) {
    let letter = letter.to_ascii_uppercase();
    let Some(index) = u32::from(letter)
        .checked_sub(u32::from('A'))
        .filter(|i| *i < 26)
    else {
        return;
    };
    // SAFETY: no arguments.
    let hides_host_drive = unsafe { GetLogicalDrives() } >> index & 1 != 0;
    tracing::debug!(drive = %letter, root = %root.display(), hides_host_drive, "virtual drive: mounted");
    let mut drives = drives_write();
    drives[index as usize] = Some(root_wide(root));
    MOUNTED_MASK.fetch_or(1u32 << index, Ordering::Release);
}

/// `root` as UTF-16, absolute, without trailing separators (a drive root
/// keeps its own).
fn root_wide(root: &Path) -> Vec<u16> {
    let root = std::path::absolute(root).unwrap_or_else(|_| root.to_owned());
    let mut wide: Vec<u16> = root.as_os_str().encode_wide().collect();
    while wide.len() > 3 && wide.last().is_some_and(|c| SEPARATORS.contains(c)) {
        wide.pop();
    }
    wide
}

const SEPARATORS: [u16; 2] = [b'\\' as u16, b'/' as u16];
const VERBATIM: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];

/// Host paths from this length on take the `\\?\` form, which lifts the
/// host's MAX_PATH limit (248 characters for a directory, 260 for a file).
const LONG: usize = 248;

/// Normalizes `tail` (resolving `.` and `..` clamped at root) and appends it
/// to `out`, separated by `\`.
fn append_normalized_tail(out: &mut Vec<u16>, tail: &[u16]) {
    let backslash = u16::from(b'\\');
    while out.len() > 3 && out.last() == Some(&backslash) {
        out.pop();
    }
    let dot = u16::from(b'.');
    let mut parts: Vec<&[u16]> = Vec::new();
    for part in tail.split(|c| SEPARATORS.contains(c)) {
        match part {
            [] => {}
            [d] if *d == dot => {}
            [d, e] if [*d, *e] == [dot; 2] => drop(parts.pop()),
            _ => parts.push(part),
        }
    }
    for part in parts {
        if out.last() != Some(&backslash) {
            out.push(backslash);
        }
        out.extend_from_slice(part);
    }
}

/// `root` and the title's `tail` as a `\\?\` path. That form turns off the
/// host's own clean-up, so `/` becomes `\` and `.` and `..` are resolved
/// here (`..` stops at the root).
fn verbatim(root: &[u16], tail: &[u16]) -> Vec<u16> {
    let backslash = u16::from(b'\\');
    let mut out = if root.starts_with(&VERBATIM) {
        root.to_vec()
    } else if let Some(unc) = root.strip_prefix(&[backslash; 2][..]) {
        let mut out = VERBATIM.to_vec();
        out.extend("UNC\\".encode_utf16());
        out.extend_from_slice(unc);
        out
    } else {
        [&VERBATIM[..], root].concat()
    };
    append_normalized_tail(&mut out, tail);
    // A bare drive root (`\\?\C:`) names the raw volume device on Windows;
    // keep the trailing separator so it names the root directory (`\\?\C:\`).
    if out.last() == Some(&u16::from(b':')) {
        out.push(backslash);
    }
    out
}

/// Rewrites `path` against the given host `root`, returning a NUL-terminated
/// UTF-16 host path with `..` components clamped to `root`.
fn rewrite_with_root(root: &[u16], is_verbatim: bool, tail: &[u16]) -> Vec<u16> {
    let needs_sep = !tail.first().is_some_and(|c| SEPARATORS.contains(c));
    if is_verbatim || root.len() + usize::from(needs_sep) + tail.len() >= LONG {
        let mut out = verbatim(root, tail);
        out.push(0);
        return out;
    }
    let mut out = Vec::with_capacity(root.len() + usize::from(needs_sep) + tail.len() + 1);
    out.extend_from_slice(root);
    append_normalized_tail(&mut out, tail);
    out.push(0);
    out
}

/// The host path, NUL-terminated, for `path` (without its NUL) if it is on
/// a virtual drive.
pub(crate) fn translate(path: &[u16]) -> Option<Vec<u16>> {
    let (is_verbatim, rest) = match path.strip_prefix(&VERBATIM[..]) {
        Some(rest) => (true, rest),
        None => (false, path),
    };
    let &[letter, colon, ..] = rest else {
        return None;
    };
    if colon != u16::from(b':') {
        return None;
    }
    let index = u8::try_from(letter).ok().and_then(drive_index)?;
    if !is_mounted(index) {
        return None;
    }
    let drives = drives_read();
    let root = drives[index].as_deref()?;
    let tail = &rest[2..];
    Some(rewrite_with_root(root, is_verbatim, tail))
}

/// A title's wide path: the host path when it is on a virtual drive, else
/// the title's own pointer.
struct Wide(*const u16, Option<Vec<u16>>);

impl Wide {
    fn ptr(&self) -> *const u16 {
        self.1.as_ref().map_or(self.0, |p| p.as_ptr())
    }
}

fn wide(path: *const u16) -> Wide {
    if path.is_null() {
        return Wide(path, None);
    }
    // SAFETY: the title passes a NUL-terminated path.
    let path_slice = unsafe {
        let len = (0..).take_while(|&i| *path.add(i) != 0).count();
        std::slice::from_raw_parts(path, len)
    };
    let host = translate(path_slice);
    trace(path_slice, host.as_deref());
    Wide(path, host)
}

/// Every title path at trace level, with the host path if rewritten.
fn trace(path: &[u16], host: Option<&[u16]>) {
    tracing::trace!(
        path = %String::from_utf16_lossy(path),
        host = host.map(|h| String::from_utf16_lossy(&h[..h.len() - 1])),
        "title path: passed to the host"
    );
}

/// A narrow path (ANSI code page, as the host decodes it) on a virtual
/// drive, as a wide host path.
fn narrow(path: *const c_char) -> Option<Vec<u16>> {
    if path.is_null() {
        return None;
    }
    // SAFETY: the title passes a NUL-terminated path.
    let bytes = unsafe { CStr::from_ptr(path) }.to_bytes();
    // The drive part is ASCII in every code page; skip Win32 conversion and
    // allocation unless the drive letter is actually mounted.
    match bytes.strip_prefix(br"\\?\").unwrap_or(bytes) {
        [letter, b':', ..] if drive_index(*letter).is_some_and(is_mounted) => {}
        _ => {
            tracing::trace!(path = %String::from_utf8_lossy(bytes), "title path: passed to the host");
            return None;
        }
    }
    let len = i32::try_from(bytes.len()).ok()?;
    // SAFETY: sizing call, then a call with room for `n` units.
    let wide = unsafe {
        let n = MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0);
        let mut wide = vec![0u16; usize::try_from(n).ok()?];
        MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), n);
        wide
    };
    let host = translate(&wide);
    trace(&wide, host.as_deref());
    host
}

/// An ASCII mode string (`"rb"`, `"w, ccs=UTF-8"`) for a wide CRT call.
fn widen(mode: *const c_char) -> Vec<u16> {
    if mode.is_null() {
        return vec![0];
    }
    // SAFETY: a NUL-terminated mode string.
    let bytes = unsafe { CStr::from_ptr(mode) }.to_bytes();
    bytes.iter().map(|&b| u16::from(b)).chain([0]).collect()
}

const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;
const EACCES: i32 = 13;

/// Normalizes a Windows host path lexically into lowercase `x:\...` form.
/// Rejects NULs, device namespaces (`\\.\`, `\??\`, `\\?\GLOBALROOT`, `\\?\Volume{`),
/// UNC paths, and drive-relative paths (`C:foo`).
fn normalize_host_str(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let mut s = raw.replace('/', "\\");
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        let upper = rest.to_ascii_uppercase();
        if upper.starts_with("UNC\\") || upper.starts_with("GLOBALROOT") || upper.starts_with("VOLUME{") {
            return None;
        }
        s = rest.to_owned();
    } else if s.starts_with(r"\\") || s.starts_with(r"\??\") {
        return None;
    }
    let bytes = s.as_bytes();
    let abs = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        if bytes.len() >= 3 && bytes[2] != b'\\' {
            return None;
        }
        PathBuf::from(&s)
    } else {
        std::env::current_dir().ok()?.join(&s)
    };
    let abs_str = abs.to_string_lossy();
    let abs_bytes = abs_str.as_bytes();
    if abs_bytes.len() < 2 || !abs_bytes[0].is_ascii_alphabetic() || abs_bytes[1] != b':' {
        return None;
    }
    let drive = (abs_bytes[0] as char).to_ascii_lowercase();
    let rest = abs_str[2..].trim_start_matches('\\');
    let mut stack: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            _ => stack.push(part),
        }
    }
    if stack.is_empty() {
        Some(format!("{drive}:\\"))
    } else {
        Some(format!("{drive}:\\{}", stack.join("\\").to_ascii_lowercase()))
    }
}

fn path_within_roots(candidate: &str, roots: &[String]) -> bool {
    roots.iter().any(|root| {
        if candidate == root {
            return true;
        }
        if root.ends_with('\\') {
            candidate.starts_with(root.as_str())
        } else {
            candidate.len() > root.len()
                && candidate.as_bytes()[root.len()] == b'\\'
                && candidate.starts_with(root.as_str())
        }
    })
}

fn canonical_roots(raw_roots: &[PathBuf]) -> Vec<String> {
    let mut out = Vec::new();
    for root in raw_roots {
        if root.as_os_str().is_empty() {
            continue;
        }
        let abs = std::path::absolute(root).unwrap_or_else(|_| root.clone());
        if let Some(norm) = normalize_host_str(&abs.to_string_lossy())
            && !out.contains(&norm)
        {
            out.push(norm);
        }
        if let Ok(canon) = std::fs::canonicalize(&abs)
            && let Some(norm) = normalize_host_str(&canon.to_string_lossy())
            && !out.contains(&norm)
        {
            out.push(norm);
        }
    }
    out
}

fn allowed_root_paths() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = drives_read()
        .iter()
        .filter_map(|opt| opt.as_deref())
        .map(|wide| PathBuf::from(String::from_utf16_lossy(wide)))
        .collect();
    for var in ["LARP_DATA_DIR", "LARP_CACHE_DIR"] {
        if let Some(dir) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            roots.push(PathBuf::from(dir));
        }
    }
    let storage = crate::runtime::title().storage;
    if !storage.as_os_str().is_empty() {
        roots.push(storage);
    }
    roots
}

fn is_allowed_host_path_with_roots(raw: &str, raw_roots: &[PathBuf]) -> bool {
    let Some(norm) = normalize_host_str(raw) else {
        return false;
    };
    let roots = canonical_roots(raw_roots);
    if !path_within_roots(&norm, &roots) {
        return false;
    }
    // Also verify the deepest existing ancestor inside `roots` after symlink/junction resolution.
    let mut probe = PathBuf::from(&norm);
    loop {
        let Some(probe_norm) = normalize_host_str(&probe.to_string_lossy()) else {
            return false;
        };
        if !path_within_roots(&probe_norm, &roots) {
            break;
        }
        if probe.exists() {
            if let Ok(canon) = std::fs::canonicalize(&probe) {
                let Some(canon_norm) = normalize_host_str(&canon.to_string_lossy()) else {
                    return false;
                };
                return path_within_roots(&canon_norm, &roots);
            }
            return true;
        }
        if !probe.pop() {
            break;
        }
    }
    true
}

fn is_allowed_host_wide(wide_nul: &[u16]) -> bool {
    let slice = wide_nul.strip_suffix(&[0]).unwrap_or(wide_nul);
    let Ok(raw) = String::from_utf16(slice) else {
        return false;
    };
    is_allowed_host_path_with_roots(&raw, &allowed_root_paths())
}

fn allow_write_wide(path: *const u16, resolved: &Wide) -> bool {
    if let Some(host) = &resolved.1 {
        if is_allowed_host_wide(host) {
            return true;
        }
    } else if !path.is_null() {
        // SAFETY: title passes a NUL-terminated wide path.
        let len = unsafe { (0..).take_while(|&i| *path.add(i) != 0).count() };
        let slice = unsafe { std::slice::from_raw_parts(path, len) };
        if is_allowed_host_wide(slice) {
            return true;
        }
    }
    let shown = if path.is_null() {
        "<null>".to_owned()
    } else {
        let len = unsafe { (0..).take_while(|&i| *path.add(i) != 0).count() };
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(path, len) })
    };
    tracing::warn!(path = %shown, "files: blocked host write/create/delete outside allowed roots");
    false
}

fn allow_write_narrow(path: *const c_char, translated: Option<&[u16]>) -> bool {
    if let Some(host) = translated {
        if is_allowed_host_wide(host) {
            return true;
        }
    } else if !path.is_null() {
        // SAFETY: title passes a NUL-terminated narrow path.
        let bytes = unsafe { CStr::from_ptr(path) }.to_bytes();
        if let Ok(len) = i32::try_from(bytes.len()) {
            let wide_buf = unsafe {
                let n = MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0);
                usize::try_from(n).ok().map(|n| {
                    let mut wide_buf = vec![0u16; n];
                    MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, wide_buf.as_mut_ptr(), n as i32);
                    wide_buf
                })
            };
            if let Some(wide_buf) = wide_buf
                && is_allowed_host_wide(&wide_buf)
            {
                return true;
            }
        }
    }
    let shown = if path.is_null() {
        "<null>".to_owned()
    } else {
        unsafe { CStr::from_ptr(path) }.to_string_lossy().into_owned()
    };
    tracing::warn!(path = %shown, "files: blocked host write/create/delete outside allowed roots");
    false
}

fn write_access_requested(access: u32, disposition: u32, flags: u32) -> bool {
    const WRITE_MASK: u32 =
        0x4000_0000 // GENERIC_WRITE
        | 0x1000_0000 // GENERIC_ALL
        | 0x0200_0000 // MAXIMUM_ALLOWED
        | 0x0001_0000 // DELETE
        | 0x0004_0000 // WRITE_DAC
        | 0x0008_0000 // WRITE_OWNER
        | 0x0000_0002 // FILE_WRITE_DATA
        | 0x0000_0004 // FILE_APPEND_DATA
        | 0x0000_0010 // FILE_WRITE_EA
        | 0x0000_0100; // FILE_WRITE_ATTRIBUTES
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    (access & WRITE_MASK) != 0 || disposition != OPEN_EXISTING || (flags & FILE_FLAG_DELETE_ON_CLOSE) != 0
}

fn wide_mode_writes(mode: *const u16) -> bool {
    if mode.is_null() {
        return true;
    }
    // SAFETY: NUL-terminated mode string.
    let len = unsafe { (0..).take_while(|&i| *mode.add(i) != 0).count() };
    let slice = unsafe { std::slice::from_raw_parts(mode, len) };
    let s = String::from_utf16_lossy(slice);
    s.chars().any(|c| matches!(c, 'w' | 'W' | 'a' | 'A' | '+' | 'x' | 'X'))
}

fn narrow_mode_writes(mode: *const c_char) -> bool {
    if mode.is_null() {
        return true;
    }
    // SAFETY: NUL-terminated mode string.
    let bytes = unsafe { CStr::from_ptr(mode) }.to_bytes();
    bytes.iter().any(|&b| matches!(b, b'w' | b'W' | b'a' | b'A' | b'+' | b'x' | b'X'))
}

fn posix_flags_write(flags: i32) -> bool {
    const O_WRONLY: i32 = 0x0001;
    const O_RDWR: i32 = 0x0002;
    const O_APPEND: i32 = 0x0008;
    const O_TEMPORARY: i32 = 0x0040;
    const O_CREAT: i32 = 0x0100;
    const O_TRUNC: i32 = 0x0200;
    const O_EXCL: i32 = 0x0400;
    (flags & (O_WRONLY | O_RDWR | O_APPEND | O_TEMPORARY | O_CREAT | O_TRUNC | O_EXCL)) != 0
}

fn cpp_mode_writes(mode: i32) -> bool {
    const IOS_OUT: i32 = 0x02;
    const IOS_APP: i32 = 0x08;
    const IOS_TRUNC: i32 = 0x10;
    (mode & (IOS_OUT | IOS_APP | IOS_TRUNC)) != 0
}

type Handle = *mut c_void;
type File = *mut c_void;

// kernel32 and its file API sets.

pub extern "system" fn CreateFileW(
    path: *const u16,
    access: u32,
    share: u32,
    security: *const c_void,
    disposition: u32,
    flags: u32,
    template: Handle,
) -> Handle {
    let p = wide(path);
    if write_access_requested(access, disposition, flags) && !allow_write_wide(path, &p) {
        // SAFETY: plain SetLastError.
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        return INVALID_HANDLE_VALUE;
    }
    host!("kernel32.dll", "CreateFileW": extern "system" fn(*const u16, u32, u32, *const c_void, u32, u32, Handle) -> Handle)(
        p.ptr(),
        access,
        share,
        security,
        disposition,
        flags,
        template,
    )
}

pub extern "system" fn CreateFileA(
    path: *const c_char,
    access: u32,
    share: u32,
    security: *const c_void,
    disposition: u32,
    flags: u32,
    template: Handle,
) -> Handle {
    let translated = narrow(path);
    if write_access_requested(access, disposition, flags)
        && !allow_write_narrow(path, translated.as_deref())
    {
        // SAFETY: plain SetLastError.
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        return INVALID_HANDLE_VALUE;
    }
    match translated {
        Some(p) => {
            host!("kernel32.dll", "CreateFileW": extern "system" fn(*const u16, u32, u32, *const c_void, u32, u32, Handle) -> Handle)(
                p.as_ptr(),
                access,
                share,
                security,
                disposition,
                flags,
                template,
            )
        }
        None => {
            host!("kernel32.dll", "CreateFileA": extern "system" fn(*const c_char, u32, u32, *const c_void, u32, u32, Handle) -> Handle)(
                path,
                access,
                share,
                security,
                disposition,
                flags,
                template,
            )
        }
    }
}

/// Used by Bink.
pub extern "system" fn CreateFile2(
    path: *const u16,
    access: u32,
    share: u32,
    disposition: u32,
    params: *const c_void,
) -> Handle {
    let p = wide(path);
    // `CREATEFILE2_EXTENDED_PARAMETERS` has `dwFileFlags` at offset 8 if provided.
    let flags = if params.is_null() {
        0
    } else {
        // SAFETY: caller passes valid `CREATEFILE2_EXTENDED_PARAMETERS` when non-null; `dwSize` >= 12.
        unsafe {
            let size = *(params as *const u32);
            if size >= 12 { *(params as *const u32).add(2) } else { 0 }
        }
    };
    if write_access_requested(access, disposition, flags) && !allow_write_wide(path, &p) {
        // SAFETY: plain SetLastError.
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        return INVALID_HANDLE_VALUE;
    }
    host!("kernel32.dll", "CreateFile2": extern "system" fn(*const u16, u32, u32, u32, *const c_void) -> Handle)(
        p.ptr(),
        access,
        share,
        disposition,
        params,
    )
}

pub extern "system" fn DeleteFileA(path: *const c_char) -> i32 {
    let translated = narrow(path);
    if !allow_write_narrow(path, translated.as_deref()) {
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        return 0;
    }
    match translated {
        Some(p) => {
            host!("kernel32.dll", "DeleteFileW": extern "system" fn(*const u16) -> i32)(p.as_ptr())
        }
        None => {
            host!("kernel32.dll", "DeleteFileA": extern "system" fn(*const c_char) -> i32)(path)
        }
    }
}

pub extern "system" fn DeleteFileW(path: *const u16) -> i32 {
    let p = wide(path);
    if !allow_write_wide(path, &p) {
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        return 0;
    }
    host!("kernel32.dll", "DeleteFileW": extern "system" fn(*const u16) -> i32)(p.ptr())
}

pub extern "system" fn RemoveDirectoryW(path: *const u16) -> i32 {
    let p = wide(path);
    if !allow_write_wide(path, &p) {
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        return 0;
    }
    host!("kernel32.dll", "RemoveDirectoryW": extern "system" fn(*const u16) -> i32)(p.ptr())
}

pub extern "system" fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32 {
    let p = wide(path);
    if !allow_write_wide(path, &p) {
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        return 0;
    }
    host!("kernel32.dll", "SetFileAttributesW": extern "system" fn(*const u16, u32) -> i32)(
        p.ptr(),
        attributes,
    )
}

pub extern "system" fn GetFileAttributesA(path: *const c_char) -> u32 {
    match narrow(path) {
        Some(p) => {
            host!("kernel32.dll", "GetFileAttributesW": extern "system" fn(*const u16) -> u32)(
                p.as_ptr(),
            )
        }
        None => {
            host!("kernel32.dll", "GetFileAttributesA": extern "system" fn(*const c_char) -> u32)(
                path,
            )
        }
    }
}

pub extern "system" fn CreateDirectoryW(path: *const u16, security: *const c_void) -> i32 {
    let p = wide(path);
    if !allow_write_wide(path, &p) {
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        return 0;
    }
    host!("kernel32.dll", "CreateDirectoryW": extern "system" fn(*const u16, *const c_void) -> i32)(
        p.ptr(),
        security,
    )
}

pub extern "system" fn GetFileAttributesExW(
    path: *const u16,
    level: i32,
    info: *mut c_void,
) -> i32 {
    let p = wide(path);
    host!("kernel32.dll", "GetFileAttributesExW": extern "system" fn(*const u16, i32, *mut c_void) -> i32)(
        p.ptr(),
        level,
        info,
    )
}

pub extern "system" fn GetFileAttributesW(path: *const u16) -> u32 {
    let p = wide(path);
    host!("kernel32.dll", "GetFileAttributesW": extern "system" fn(*const u16) -> u32)(p.ptr())
}

pub extern "system" fn GetDiskFreeSpaceExW(
    path: *const u16,
    available: *mut u64,
    total: *mut u64,
    free: *mut u64,
) -> i32 {
    let p = wide(path);
    host!("kernel32.dll", "GetDiskFreeSpaceExW": extern "system" fn(*const u16, *mut u64, *mut u64, *mut u64) -> i32)(
        p.ptr(),
        available,
        total,
        free,
    )
}

/// Wants a volume root: a virtual drive answers for the host volume its
/// folder is on.
pub extern "system" fn GetDiskFreeSpaceW(
    root: *const u16,
    sectors_per_cluster: *mut u32,
    bytes_per_sector: *mut u32,
    free_clusters: *mut u32,
    clusters: *mut u32,
) -> i32 {
    let mut p = wide(root);
    if let Some(host) = &mut p.1 {
        let slice = host.strip_prefix(&VERBATIM[..]).unwrap_or(&host[..]);
        if let [letter, colon, sep, ..] = *slice
            && colon == u16::from(b':')
            && SEPARATORS.contains(&sep)
        {
            *host = vec![letter, colon, sep, 0];
        }
    }
    host!("kernel32.dll", "GetDiskFreeSpaceW": extern "system" fn(*const u16, *mut u32, *mut u32, *mut u32, *mut u32) -> i32)(
        p.ptr(),
        sectors_per_cluster,
        bytes_per_sector,
        free_clusters,
        clusters,
    )
}

pub extern "system" fn FindFirstFileW(path: *const u16, data: *mut c_void) -> Handle {
    let p = wide(path);
    host!("kernel32.dll", "FindFirstFileW": extern "system" fn(*const u16, *mut c_void) -> Handle)(
        p.ptr(),
        data,
    )
}

pub extern "system" fn FindFirstFileExW(
    path: *const u16,
    level: i32,
    data: *mut c_void,
    search: i32,
    filter: *mut c_void,
    flags: u32,
) -> Handle {
    let p = wide(path);
    host!("kernel32.dll", "FindFirstFileExW": extern "system" fn(*const u16, i32, *mut c_void, i32, *mut c_void, u32) -> Handle)(
        p.ptr(),
        level,
        data,
        search,
        filter,
        flags,
    )
}

pub extern "system" fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32 {
    let (from_w, to_w) = (wide(from), wide(to));
    if !allow_write_wide(from, &from_w) || !allow_write_wide(to, &to_w) {
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        return 0;
    }
    host!("kernel32.dll", "MoveFileExW": extern "system" fn(*const u16, *const u16, u32) -> i32)(
        from_w.ptr(),
        to_w.ptr(),
        flags,
    )
}

pub extern "system" fn SetCurrentDirectoryA(path: *const c_char) -> i32 {
    match narrow(path) {
        Some(p) => {
            host!("kernel32.dll", "SetCurrentDirectoryW": extern "system" fn(*const u16) -> i32)(
                p.as_ptr(),
            )
        }
        None => {
            host!("kernel32.dll", "SetCurrentDirectoryA": extern "system" fn(*const c_char) -> i32)(
                path,
            )
        }
    }
}

// The C runtime (ucrtbase, which the title's CRT imports bind to).

pub extern "C" fn _wfopen(path: *const u16, mode: *const u16) -> File {
    let p = wide(path);
    if wide_mode_writes(mode) && !allow_write_wide(path, &p) {
        return std::ptr::null_mut();
    }
    host!("ucrtbase.dll", "_wfopen": extern "C" fn(*const u16, *const u16) -> File)(p.ptr(), mode)
}

pub extern "C" fn _wfopen_s(out: *mut File, path: *const u16, mode: *const u16) -> i32 {
    let p = wide(path);
    if wide_mode_writes(mode) && !allow_write_wide(path, &p) {
        if !out.is_null() {
            // SAFETY: caller provides `out` pointer for FILE*.
            unsafe { out.write(std::ptr::null_mut()) };
        }
        return EACCES;
    }
    host!("ucrtbase.dll", "_wfopen_s": extern "C" fn(*mut File, *const u16, *const u16) -> i32)(
        out,
        p.ptr(),
        mode,
    )
}

pub extern "C" fn _wfsopen(path: *const u16, mode: *const u16, share: i32) -> File {
    let p = wide(path);
    if wide_mode_writes(mode) && !allow_write_wide(path, &p) {
        return std::ptr::null_mut();
    }
    host!("ucrtbase.dll", "_wfsopen": extern "C" fn(*const u16, *const u16, i32) -> File)(
        p.ptr(),
        mode,
        share,
    )
}

// Kernel reads into title memory. The GPU side leaves blocks of title GPU
// buffers read-only to see the title's next write, and the kernel's writes
// fail there instead of faulting into its handler; the title's
// synchronous reads (title+0x313fc0) read straight into 4 KiB-aligned
// destinations and retry a failed `ReadFile` forever. So the destination
// is opened first. A block guarded again before the kernel writes it (the
// guard over all the views of a page protects other views from other
// threads) fails that `ReadFile`, and the title's retry opens it again;
// `fread` has no such retry and reads beside instead (see there).

pub extern "system" fn ReadFile(
    file: *mut c_void,
    buffer: *mut u8,
    len: u32,
    read: *mut u32,
    overlapped: *mut c_void,
) -> i32 {
    use windows_sys::Win32::Foundation::{ERROR_IO_PENDING, GetLastError, SetLastError};
    // Opened before the read; the consumers of the bytes are told once they
    // are in, whether the read succeeded or failed (part may be written).
    larp_gpu::kernel_write_begins(buffer as usize, len as usize);
    let (done, error) = {
        // The kernel's write into a page that is not mapped fails the read
        // with no fault a handler could wait out: no change of the runtime's
        // takes a view under these bytes away meanwhile (a view is taken
        // away whole and mapped again to change one page of it, `xmem.rs`).
        // A read that completes later (overlapped) is not held.
        let _held = larp_gpu::title_memory_reading(buffer as usize, len as usize);
        let done = host!("kernel32.dll", "ReadFile": extern "system" fn(*mut c_void, *mut u8, u32, *mut u32, *mut c_void) -> i32)(
            file, buffer, len, read, overlapped,
        );
        // SAFETY: plain call.
        (done, unsafe { GetLastError() })
    };
    // An overlapped read still under way gets its bytes later, and nothing
    // here sees it end: its consumers are told now, before the bytes are in.
    // The title's callers read synchronously, so any such read says that
    // premise is wrong (said with their count, at each power of two).
    if done == 0 && error == ERROR_IO_PENDING {
        static PENDING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = PENDING.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::warn!(
                n,
                len,
                buffer = format_args!("{:#x}", buffer as usize),
                "ReadFile: an overlapped read into title memory completes later; its consumers are told before its bytes are in"
            );
        }
    }
    larp_gpu::kernel_wrote(buffer as usize, len as usize);
    // The title reads the read's own error, not one of the telling's.
    // SAFETY: plain call.
    unsafe { SetLastError(error) };
    done
}

/// The bytes a `fread` of `count` items of `size` asks for, or `None`
/// where the product overflows `usize`.
fn fread_total(size: usize, count: usize) -> Option<usize> {
    size.checked_mul(count)
}

/// The host CRT reads large requests straight into the caller's buffer
/// through the kernel, whose write fails on a guarded block instead of
/// faulting into the guard. So the bytes are read beside, a chunk at a time
/// (a caller may ask for far more than the file holds), and copied in from
/// user mode, where a guarded block faults into the guard like the title's
/// own writes. Returns the items read, as the CRT does; the bytes of a
/// partial last item are copied too, as the CRT leaves them.
pub extern "C" fn fread(buffer: *mut u8, size: usize, count: usize, stream: File) -> usize {
    let read = host!("ucrtbase.dll", "fread": extern "C" fn(*mut u8, usize, usize, File) -> usize);
    // An overflowing request goes to the CRT as-is, like the null-buffer
    // case below, never through the chunked copy with a saturated total:
    // saturating to `usize::MAX` would stream the whole file past the
    // caller's buffer where the CRT's own arithmetic wraps instead.
    let Some(total) = fread_total(size, count) else {
        return read(buffer, size, count, stream);
    };
    if buffer.is_null() || total == 0 {
        // The CRT's own checks and answer (EINVAL, or nothing to read).
        return read(buffer, size, count, stream);
    }
    const CHUNK: usize = 1 << 20;
    thread_local! {
        static BESIDE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let cap = total.min(CHUNK);
    let read_into = |beside: &mut Vec<u8>| {
        if beside.len() < cap {
            if beside.capacity() < cap {
                let extra = cap - beside.len();
                beside.reserve_exact(extra);
            }
            beside.resize(cap, 0);
        }
        let mut done = 0;
        while done < total {
            let want = (total - done).min(CHUNK);
            let n = read(beside.as_mut_ptr(), 1, want, stream);
            if n > 0 {
                // Opened before the copy; the consumers are told once the bytes
                // are in.
                larp_gpu::kernel_write_begins(buffer as usize + done, n);
                // SAFETY: the caller's buffer holds `size * count` bytes, and
                // `done + n` is at most that.
                unsafe { std::ptr::copy_nonoverlapping(beside.as_ptr(), buffer.add(done), n) };
                larp_gpu::kernel_wrote(buffer as usize + done, n);
                done += n;
            }
            if n < want {
                break;
            }
        }
        if beside.capacity() > CHUNK {
            beside.clear();
            beside.shrink_to(CHUNK);
        }
        done / size
    };
    BESIDE
        .try_with(|cell| match cell.try_borrow_mut() {
            Ok(mut beside) => read_into(&mut beside),
            Err(_) => read_into(&mut vec![0u8; cap]),
        })
        .unwrap_or_else(|_| read_into(&mut vec![0u8; cap]))
}

pub extern "C" fn fopen(path: *const c_char, mode: *const c_char) -> File {
    let translated = narrow(path);
    if narrow_mode_writes(mode) && !allow_write_narrow(path, translated.as_deref()) {
        return std::ptr::null_mut();
    }
    match translated {
        Some(p) => host!("ucrtbase.dll", "_wfopen": extern "C" fn(*const u16, *const u16) -> File)(
            p.as_ptr(),
            widen(mode).as_ptr(),
        ),
        None => {
            host!("ucrtbase.dll", "fopen": extern "C" fn(*const c_char, *const c_char) -> File)(
                path, mode,
            )
        }
    }
}

pub extern "C" fn fopen_s(out: *mut File, path: *const c_char, mode: *const c_char) -> i32 {
    let translated = narrow(path);
    if narrow_mode_writes(mode) && !allow_write_narrow(path, translated.as_deref()) {
        if !out.is_null() {
            unsafe { out.write(std::ptr::null_mut()) };
        }
        return EACCES;
    }
    match translated {
        Some(p) => {
            host!("ucrtbase.dll", "_wfopen_s": extern "C" fn(*mut File, *const u16, *const u16) -> i32)(
                out,
                p.as_ptr(),
                widen(mode).as_ptr(),
            )
        }
        None => {
            host!("ucrtbase.dll", "fopen_s": extern "C" fn(*mut File, *const c_char, *const c_char) -> i32)(
                out, path, mode,
            )
        }
    }
}

/// `_open(path, flags[, mode])` is variadic; on x64 the optional integer
/// travels in the same register either way, so it is passed on as is.
pub extern "C" fn _open(path: *const c_char, flags: i32, mode: i32) -> i32 {
    let translated = narrow(path);
    if posix_flags_write(flags) && !allow_write_narrow(path, translated.as_deref()) {
        return -1;
    }
    match translated {
        Some(p) => host!("ucrtbase.dll", "_wopen": extern "C" fn(*const u16, i32, i32) -> i32)(
            p.as_ptr(),
            flags,
            mode,
        ),
        None => host!("ucrtbase.dll", "_open": extern "C" fn(*const c_char, i32, i32) -> i32)(
            path, flags, mode,
        ),
    }
}

/// See [`_open`]; used by libHttpClient.
pub extern "C" fn _wopen(path: *const u16, flags: i32, mode: i32) -> i32 {
    let p = wide(path);
    if posix_flags_write(flags) && !allow_write_wide(path, &p) {
        return -1;
    }
    host!("ucrtbase.dll", "_wopen": extern "C" fn(*const u16, i32, i32) -> i32)(
        p.ptr(),
        flags,
        mode,
    )
}

pub extern "C" fn _wstat64(path: *const u16, stat: *mut c_void) -> i32 {
    let p = wide(path);
    host!("ucrtbase.dll", "_wstat64": extern "C" fn(*const u16, *mut c_void) -> i32)(p.ptr(), stat)
}

pub extern "C" fn _stat64i32(path: *const c_char, stat: *mut c_void) -> i32 {
    match narrow(path) {
        Some(p) => {
            host!("ucrtbase.dll", "_wstat64i32": extern "C" fn(*const u16, *mut c_void) -> i32)(
                p.as_ptr(),
                stat,
            )
        }
        None => {
            host!("ucrtbase.dll", "_stat64i32": extern "C" fn(*const c_char, *mut c_void) -> i32)(
                path, stat,
            )
        }
    }
}

pub extern "C" fn remove(path: *const c_char) -> i32 {
    let translated = narrow(path);
    if !allow_write_narrow(path, translated.as_deref()) {
        return -1;
    }
    match translated {
        Some(p) => host!("ucrtbase.dll", "_wremove": extern "C" fn(*const u16) -> i32)(p.as_ptr()),
        None => host!("ucrtbase.dll", "remove": extern "C" fn(*const c_char) -> i32)(path),
    }
}

pub extern "C" fn _wchmod(path: *const u16, mode: i32) -> i32 {
    let p = wide(path);
    if !allow_write_wide(path, &p) {
        return -1;
    }
    host!("ucrtbase.dll", "_wchmod": extern "C" fn(*const u16, i32) -> i32)(p.ptr(), mode)
}

pub extern "C" fn _wutime64(path: *const u16, times: *mut c_void) -> i32 {
    let p = wide(path);
    if !allow_write_wide(path, &p) {
        return -1;
    }
    host!("ucrtbase.dll", "_wutime64": extern "C" fn(*const u16, *mut c_void) -> i32)(
        p.ptr(),
        times,
    )
}

// The C++ library: `std::basic_filebuf::open` goes through `_Fiopen`.

const FIOPEN: &str = "?_Fiopen@std@@YAPEAU_iobuf@@PEBDHH@Z";
const FIOPEN_WIDE: &str = "?_Fiopen@std@@YAPEAU_iobuf@@PEB_WHH@Z";

/// `_Fiopen(const wchar_t* path, ios_base::openmode, int protection)`.
extern "C" fn fiopen_wide(path: *const u16, mode: i32, protection: i32) -> File {
    let p = wide(path);
    if cpp_mode_writes(mode) && !allow_write_wide(path, &p) {
        return std::ptr::null_mut();
    }
    host!("msvcp140.dll", "?_Fiopen@std@@YAPEAU_iobuf@@PEB_WHH@Z": extern "C" fn(*const u16, i32, i32) -> File)(
        p.ptr(),
        mode,
        protection,
    )
}

/// `_Fiopen(const char* path, ios_base::openmode, int protection)`.
extern "C" fn fiopen(path: *const c_char, mode: i32, protection: i32) -> File {
    let translated = narrow(path);
    if cpp_mode_writes(mode) && !allow_write_narrow(path, translated.as_deref()) {
        return std::ptr::null_mut();
    }
    match translated {
        Some(p) => {
            host!("msvcp140.dll", "?_Fiopen@std@@YAPEAU_iobuf@@PEB_WHH@Z": extern "C" fn(*const u16, i32, i32) -> File)(
                p.as_ptr(),
                mode,
                protection,
            )
        }
        None => {
            host!("msvcp140.dll", "?_Fiopen@std@@YAPEAU_iobuf@@PEBDHH@Z": extern "C" fn(*const c_char, i32, i32) -> File)(
                path, mode, protection,
            )
        }
    }
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "files",
        dlls: &[
            "kernel32.dll",
            "kernelbase.dll",
            "api-ms-win-core-file-*",
            "api-ms-win-core-processenvironment-*",
            "ucrtbase.dll",
            "api-ms-win-crt-stdio-*",
            "api-ms-win-crt-filesystem-*",
            "api-ms-win-crt-time-*",
            "msvcp140.dll",
        ],
        exports: vec![
            hle_export!(ReadFile),
            hle_export!(fread),
            hle_export!(CreateFileW),
            hle_export!(CreateFileA),
            hle_export!(CreateFile2),
            hle_export!(DeleteFileA),
            hle_export!(DeleteFileW),
            hle_export!(RemoveDirectoryW),
            hle_export!(SetFileAttributesW),
            hle_export!(GetFileAttributesA),
            hle_export!(CreateDirectoryW),
            hle_export!(GetFileAttributesW),
            hle_export!(GetFileAttributesExW),
            hle_export!(GetDiskFreeSpaceExW),
            hle_export!(GetDiskFreeSpaceW),
            hle_export!(FindFirstFileW),
            hle_export!(FindFirstFileExW),
            hle_export!(MoveFileExW),
            hle_export!(SetCurrentDirectoryA),
            hle_export!(_wfopen),
            hle_export!(_wfopen_s),
            hle_export!(_wfsopen),
            hle_export!(fopen),
            hle_export!(fopen_s),
            hle_export!(_open),
            hle_export!(_wopen),
            hle_export!(_wstat64),
            hle_export!(_stat64i32),
            hle_export!(remove),
            hle_export!(_wchmod),
            hle_export!(_wutime64),
            HleExport {
                name: FIOPEN,
                address: fiopen as *const () as usize,
            },
            HleExport {
                name: FIOPEN_WIDE,
                address: fiopen_wide as *const () as usize,
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn from_zutf16(w: &[u16]) -> String {
        assert_eq!(w.last(), Some(&0), "translated path must be NUL-terminated");
        String::from_utf16_lossy(&w[..w.len() - 1])
    }

    #[test]
    fn rewrite_normal_and_relative_paths() {
        let root = utf16(r"C:\Games\Title");
        assert_eq!(
            from_zutf16(&rewrite_with_root(&root, false, &utf16(r"\data\foo.rpf"))),
            r"C:\Games\Title\data\foo.rpf"
        );
        assert_eq!(
            from_zutf16(&rewrite_with_root(&root, false, &utf16("foo.rpf"))),
            r"C:\Games\Title\foo.rpf"
        );
        assert_eq!(
            from_zutf16(&rewrite_with_root(&root, false, &utf16(""))),
            r"C:\Games\Title\"
        );
        // Bare drive root already ends with `\`, so relative `G:foo` must not double it.
        let drive_root = utf16(r"C:\");
        assert_eq!(
            from_zutf16(&rewrite_with_root(&drive_root, false, &utf16("foo.rpf"))),
            r"C:\foo.rpf"
        );
    }

    #[test]
    fn rewrite_verbatim_and_unc_roots_without_double_prefix() {
        // Already-verbatim host root must not become `\\?\\\?\C:\...`.
        let vroot = utf16(r"\\?\C:\Games\Title");
        assert_eq!(
            from_zutf16(&rewrite_with_root(
                &vroot,
                true,
                &utf16(r"\data/sub\file.bin")
            )),
            r"\\?\C:\Games\Title\data\sub\file.bin"
        );

        // UNC host root must become `\\?\UNC\server\share\...`, not `\\?\\\server\...`.
        let unc_root = utf16(r"\\server\share\Title");
        assert_eq!(
            from_zutf16(&rewrite_with_root(
                &unc_root,
                true,
                &utf16(r"\data\file.bin")
            )),
            r"\\?\UNC\server\share\Title\data\file.bin"
        );

        // Bare drive root in verbatim mode must preserve the trailing `\` so it names
        // the root directory rather than the raw volume device `\\?\C:`.
        let drive_root = utf16(r"C:\");
        assert_eq!(
            from_zutf16(&rewrite_with_root(&drive_root, true, &utf16(""))),
            r"\\?\C:\"
        );
        assert_eq!(
            from_zutf16(&rewrite_with_root(&drive_root, true, &utf16(r"\"))),
            r"\\?\C:\"
        );

        // `..` resolves inside the virtual drive root without escaping above it.
        let root = utf16(r"C:\Games\Title");
        assert_eq!(
            from_zutf16(&rewrite_with_root(&root, true, &utf16(r"\a\..\b/./c"))),
            r"\\?\C:\Games\Title\b\c"
        );
        assert_eq!(
            from_zutf16(&rewrite_with_root(&root, true, &utf16(r"\..\..\escape"))),
            r"\\?\C:\Games\Title\escape"
        );
    }

    #[test]
    fn long_path_boundary_accounts_for_inserted_separator() {
        let root = utf16(r"C:\Games\Title");
        // Without a leading separator, rewriting inserts `\`, reaching exactly `LONG`.
        let tail_len = LONG - root.len() - 1;
        let tail_str = "a".repeat(tail_len);
        let rewritten = from_zutf16(&rewrite_with_root(&root, false, &utf16(&tail_str)));
        assert!(
            rewritten.starts_with(r"\\?\"),
            "expected verbatim prefix at length {}, got {rewritten}",
            root.len() + 1 + tail_len
        );
        assert_eq!(rewritten, format!(r"\\?\C:\Games\Title\{tail_str}"));
    }

    #[test]
    fn mount_at_translates_wide_and_narrow_and_skips_unmounted() {
        // Use a dedicated drive letter unlikely to collide with host drives.
        mount_at('Q', Path::new(r"C:\LarpTestRoot"));
        assert!(translate(&utf16(r"A:\windows\win.ini")).is_none());
        let wide_out = translate(&utf16(r"q:\data\pack.rpf")).expect("mounted Q:");
        assert_eq!(from_zutf16(&wide_out), r"C:\LarpTestRoot\data\pack.rpf");

        let unmounted = std::ffi::CString::new(r"A:\windows\win.ini").unwrap();
        assert!(narrow(unmounted.as_ptr()).is_none());
        let mounted = std::ffi::CString::new(r"Q:\data\pack.rpf").unwrap();
        let narrow_out = narrow(mounted.as_ptr()).expect("narrow Q:");
        assert_eq!(from_zutf16(&narrow_out), r"C:\LarpTestRoot\data\pack.rpf");
    }

    #[test]
    #[ignore = "benchmark"]
    fn benchmark_translate_and_narrow_fast_path() {
        use std::sync::Mutex;
        use std::time::Instant;

        mount_at('Q', Path::new(r"C:\LarpTestRoot"));
        let threads = 8usize;
        let iters = 200_000usize;
        let unmounted_w = utf16(r"A:\Windows\System32\kernel32.dll");
        let mounted_w = utf16(r"Q:\data\levels\world\textures.rpf");
        let unmounted_a = std::ffi::CString::new(r"A:\Windows\System32\kernel32.dll").unwrap();

        // Simulate previous Mutex<Vec<(u16, Vec<u16>)>> lookup for baseline comparison.
        let old_drives: Mutex<Vec<(u16, Vec<u16>)>> = Mutex::new(vec![
            (u16::from(b'G'), utf16(r"C:\LarpGame")),
            (u16::from(b'T'), utf16(r"C:\LarpTemp")),
            (u16::from(b'Q'), utf16(r"C:\LarpTestRoot")),
        ]);
        let old_translate = |path: &[u16]| -> Option<Vec<u16>> {
            let &[letter, colon, ..] = path else {
                return None;
            };
            if colon != u16::from(b':') {
                return None;
            }
            let letter = u16::from(
                u8::try_from(letter)
                    .ok()
                    .filter(u8::is_ascii_alphabetic)?
                    .to_ascii_uppercase(),
            );
            let drives = old_drives.lock().unwrap();
            let (_, root) = drives.iter().find(|(l, _)| *l == letter)?;
            Some(rewrite_with_root(root, false, &path[2..]))
        };
        let old_narrow = |cstr: *const c_char| -> Option<Vec<u16>> {
            let bytes = unsafe { CStr::from_ptr(cstr) }.to_bytes();
            match bytes.strip_prefix(br"\\?\").unwrap_or(bytes) {
                [letter, b':', ..] if letter.is_ascii_alphabetic() => {}
                _ => return None,
            }
            let len = i32::try_from(bytes.len()).ok()?;
            let wide = unsafe {
                let n =
                    MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0);
                let mut wide = vec![0u16; usize::try_from(n).ok()?];
                MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), n);
                wide
            };
            old_translate(&wide)
        };

        let run_mt = |f: &(dyn Fn() -> usize + Sync)| -> std::time::Duration {
            let t0 = Instant::now();
            std::thread::scope(|s| {
                for _ in 0..threads {
                    s.spawn(|| {
                        let mut acc = 0usize;
                        for _ in 0..iters {
                            acc = acc.wrapping_add(f());
                        }
                        std::hint::black_box(acc);
                    });
                }
            });
            t0.elapsed()
        };

        let old_unmounted_w = run_mt(&|| usize::from(old_translate(&unmounted_w).is_some()));
        let new_unmounted_w = run_mt(&|| usize::from(translate(&unmounted_w).is_some()));

        let old_mounted_w = run_mt(&|| old_translate(&mounted_w).map_or(0, |v| v.len()));
        let new_mounted_w = run_mt(&|| translate(&mounted_w).map_or(0, |v| v.len()));

        let old_unmounted_a = run_mt(&|| usize::from(old_narrow(unmounted_a.as_ptr()).is_some()));
        let new_unmounted_a = run_mt(&|| usize::from(narrow(unmounted_a.as_ptr()).is_some()));

        eprintln!(
            "8T x {iters} calls:\n\
             wide   unmounted: old={:.2} ms -> new={:.2} ms, speedup={:.2}x\n\
             wide   mounted:   old={:.2} ms -> new={:.2} ms, speedup={:.2}x\n\
             narrow unmounted: old={:.2} ms -> new={:.2} ms, speedup={:.2}x",
            old_unmounted_w.as_secs_f64() * 1e3,
            new_unmounted_w.as_secs_f64() * 1e3,
            old_unmounted_w.as_secs_f64() / new_unmounted_w.as_secs_f64(),
            old_mounted_w.as_secs_f64() * 1e3,
            new_mounted_w.as_secs_f64() * 1e3,
            old_mounted_w.as_secs_f64() / new_mounted_w.as_secs_f64(),
            old_unmounted_a.as_secs_f64() * 1e3,
            new_unmounted_a.as_secs_f64() * 1e3,
            old_unmounted_a.as_secs_f64() / new_unmounted_a.as_secs_f64(),
        );
    }

    #[test]
    fn an_overflowing_fread_request_has_no_total() {
        assert_eq!(super::fread_total(4, 1024), Some(4096));
        assert_eq!(super::fread_total(0, usize::MAX), Some(0));
        assert_eq!(super::fread_total(usize::MAX, 2), None);
        assert_eq!(super::fread_total(usize::MAX / 2 + 1, 2), None);
    }
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn write_sandbox_allows_virtual_roots_and_blocks_host_paths() {
        let roots = vec![
            PathBuf::from(r"C:\CNF-Test\Data"),
            PathBuf::from(r"C:\CNF-Test\Cache"),
        ];
        assert!(is_allowed_host_path_with_roots(r"C:\CNF-Test\Data\save.bin", &roots));
        assert!(is_allowed_host_path_with_roots(r"\\?\C:\CNF-Test\Cache\sub\p.bin", &roots));
        assert!(is_allowed_host_path_with_roots(r"c:/cnf-test/data/a/../b.bin", &roots));
        // Prefix confusion must fail.
        assert!(!is_allowed_host_path_with_roots(r"C:\CNF-Test\DataEvil\x.bin", &roots));
        // Traversal out of root must fail.
        assert!(!is_allowed_host_path_with_roots(r"C:\CNF-Test\Data\..\..\Windows\System32\evil.dll", &roots));
        // Arbitrary host paths, UNC, and device paths must fail.
        assert!(!is_allowed_host_path_with_roots(r"C:\Windows\System32\cmd.exe", &roots));
        assert!(!is_allowed_host_path_with_roots(r"\\server\share\evil.txt", &roots));
        assert!(!is_allowed_host_path_with_roots(r"\\.\PhysicalDrive0", &roots));
    }

    #[test]
    fn virtual_drive_translation_clamps_parent_traversal() {
        mount_at('T', Path::new(r"C:\CNF-Test\Temp"));
        let wide_in: Vec<u16> = r"T:\..\..\Windows\System32\evil.txt".encode_utf16().collect();
        let translated = translate(&wide_in).expect("virtual drive should translate");
        let text = String::from_utf16_lossy(&translated[..translated.len() - 1]);
        assert_eq!(text, r"C:\CNF-Test\Temp\Windows\System32\evil.txt");
    }
}

# Security Policy — Hive Queen Hardened Fork (v1.0.0)

This fork of `larpcity/larp` (base commit `37fa8a2` / `v1.2.6-rc.1`) enforces strict local-only, least-privilege security invariants:

1. **Zero `.bat` Scripts / Zero Antivirus Tampering:** All upstream `.bat` launchers — including `2b-Optional-Defender-Exclusion-RunAsAdmin.bat` (`Add-MpPreference`) and `2-Fix-NVIDIA-ShaderHeap-RunAsAdmin.bat` — are permanently removed. Only clean `.cmd` wrappers (`docs/launchers/Play-SeriesS.cmd`, `Play-SeriesX.cmd`) or direct invocation via **Hive Queen Launcher** are supported.
2. **Zero Silent Code Injection / Zero PEB Spoofing:**
   - `/DELAYLOAD:winmm.dll` is removed from `apps/larp/build.rs`.
   - `PEB.Ldr` process-name spoofing (`apps/larp/src/host_name.rs`) is neutralized.
   - Automatic scanning of `mods\`, `mfg\`, `winmm.dll`, and ambient `LARP_MFG_UNLOCKER*` variables is permanently disabled.
3. **Transparent Opt-In MFG (SHA-256 Locked):**
   - For legacy GPU users (e.g. RTX 20/30) who explicitly opt in via **Hive Queen Launcher**, `apps/larp/src/mods.rs` loads a single user-selected absolute `.dll` **only** when both `HIVEQUEEN_EXPLICIT_MFG_DLL` and `HIVEQUEEN_EXPLICIT_MFG_SHA256` are provided and the on-disk FIPS 180-4 SHA-256 digest matches in constant time.
4. **Read-Only Driver Access in `larp.exe`:**
   - `apps/larp/src/nvprofile.rs` contains zero NVAPI DRS write symbols (`SaveSettings`, `CreateProfile`, `DeleteProfile`, `SetSetting`). Optional NVIDIA Shader Heap profile configuration (`0x001ABC0F`) is handled transparently and explicitly by **Hive Queen Launcher** upon user consent.
5. **DLL Search-Order Hardening:**
   - `dlss.rs`, `reflex.rs`, `aftermath.rs`, and `pix/mod.rs` use `LoadLibraryExW` with `LOAD_LIBRARY_SEARCH_SYSTEM32` / `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR`.
6. **Filesystem Write Sandbox:**
   - `crates/larp-hle/src/modules/files.rs` clamps `ParentDir` (`..`) traversal and blocks host writes outside mounted virtual roots, UNC shares, and raw device paths (`files::security_tests`).
7. **Offline-First & Integrity-Pinned:**
   - Zero outbound network/auto-updater code in `larp.exe`; binary and `shader-replace` directory hashes are verified via `HiveQueen`'s `security-manifest.json` prior to every launch.

See [`FORK_CHANGES.md`](FORK_CHANGES.md) for the complete diff against upstream `larpcity/larp`.

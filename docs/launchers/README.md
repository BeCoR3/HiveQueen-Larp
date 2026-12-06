# Launchers — Hive Queen Hardened Fork (v1.0.0)

All upstream `.bat` files (including `2b-Optional-Defender-Exclusion-RunAsAdmin.bat` and `2-Fix-NVIDIA-ShaderHeap-RunAsAdmin.bat`) were removed in this fork.

Use either:
- **Hive Queen Launcher (`HiveQueen.exe`)** — launches `larp.exe` directly with SHA-256 verification and transparent opt-in controls for NVIDIA Shader Heap (`0x001ABC0F`) and SHA-256-locked MFG DLLs; or
- **`Play-SeriesS.cmd` / `Play-SeriesX.cmd`** — minimal, auditable wrappers with zero PowerShell, zero UAC elevation, and zero Windows Defender modifications.

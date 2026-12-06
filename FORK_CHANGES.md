# Hive Queen Hardened Fork — v1.1.0 (Base: `larpcity/larp` @ `0605797` / `v1.3.1-rc.3+`)

Este repositório é um **fork endurecido (*hardened*)** de [`larpcity/larp`](https://github.com/larpcity/larp) baseado no commit **`0605797`** (`v1.3.1-rc.3+`, 2026-12-10), contendo **todas as correções de bugs e melhorias de desempenho do upstream** (`v1.2.4` → `v1.3.0` → `v1.3.1-rc.3+`) combinadas com a **remoção e neutralização de todas as superfícies de risco de segurança** identificadas em auditoria forense.

---

## Resumo das Alterações em Relação à Base (`larpcity/larp` @ `37fa8a2`)

| Área / Arquivo | Comportamento na Base (`larpcity/larp`) | Alteração no Fork `Hive Queen v1.0.0` |
|---|---|---|
| **Scripts `.bat` (`docs/launchers/*.bat`)** | 9 scripts `.bat`, incluindo `2b-Optional-Defender-Exclusion-RunAsAdmin.bat` (`Add-MpPreference -ExclusionPath` via PowerShell Admin) e `2-Fix-NVIDIA-ShaderHeap-RunAsAdmin.bat` (elevação UAC). | **Todos os 9 `.bat` foram removidos.** Substituídos por `Play-SeriesS.cmd` e `Play-SeriesX.cmd` limpos (zero PowerShell, zero UAC, zero manipulação do Defender) ou lançamento direto pelo **Hive Queen Launcher**. |
| **Linker Delay-Load (`apps/larp/build.rs`)** | Passava `/DELAYLOAD:winmm.dll` ao linker MSVC, permitindo *DLL sideloading* silencioso de `winmm.dll` na pasta do executável. | **`/DELAYLOAD:winmm.dll` removido.** Mantida compilação paralela de shaders e `-Qstrip_debug`. |
| **PEB Spoofing (`apps/larp/src/host_name.rs`)** | Alterava `PEB.Ldr` (`FullDllName` / `BaseDllName`) em memória para mascarar o nome do executável (`LARP_HOST_NAME`). | **Neutralizado** para um *no-op* seguro (`Guard` / `apply()`). O processo nunca mascara sua própria identidade na memória do Windows. |
| **Carregamento de Mods / MFG (`apps/larp/src/mods.rs`)** | Escaneava automaticamente `mods\`, `mfg\`, `%LOCALAPPDATA%\larp\mfg\`, `<exe>\winmm.dll` e `MFGUnlocker.dll` via `LoadLibraryW` sem verificação de integridade. | **Desativado por padrão (zero autoload).** Adicionado modo **Opt-In Transparente com Trava SHA-256** para quem possui placas mais antigas (RTX 20/30): só carrega uma DLL se o usuário ativar explicitamente no Hive Queen Launcher passando `HIVEQUEEN_EXPLICIT_MFG_DLL` (caminho absoluto) **e** `HIVEQUEEN_EXPLICIT_MFG_SHA256` (hash exato de 64 hex chars). O `larp.exe` recalcula o SHA-256 em disco em tempo constante e **recusa carregar** em qualquer divergência, usando `LoadLibraryExW(..., LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR \| LOAD_LIBRARY_SEARCH_SYSTEM32)`. |
| **Perfil NVIDIA (`apps/larp/src/nvprofile.rs`)** | Incluía chamadas de escrita no driver NVIDIA (`NvAPI_DRS_SaveSettings`, `CreateProfile`, `DeleteProfile`, `SetSetting`) dentro do binário do jogo. | **`larp.exe` é estritamente SOMENTE LEITURA** (`query_heap_mb`, `status`, `own_name`). Todas as funções de escrita DRS foram removidas do `larp.exe`. Quem precisar configurar o *Shader Heap* (`0x001ABC0F`) pode fazê-lo de forma transparente e explícita pela aba **Opções Avançadas (Opt-In)** do **Hive Queen Launcher**. |
| **Carregamento de DLLs GPU (`dlss.rs`, `reflex.rs`, `aftermath.rs`, `pix/mod.rs`, `fence.rs`)** | Usavam `LoadLibraryW` sem restringir a ordem de busca de DLLs (incluindo novo `LoadLibraryW` adicionado em `fence.rs` na `v1.3.x`, suscetível a *DLL search-order hijacking*). | **Endurecido** para `LoadLibraryExW` com `LOAD_LIBRARY_SEARCH_SYSTEM32` (e `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR \| LOAD_LIBRARY_SEARCH_SYSTEM32` para caminhos absolutos verificados), removendo fallbacks relativos como `"_nvngx.dll"`. |
| **Sandbox de Arquivos (`crates/larp-hle/src/modules/files.rs`)** | Tradução de drives virtuais sem trava estrita de escrita ou *clamp* de `..` em todos os caminhos. | **Adicionado sandbox de escrita** (bloqueia escrita fora das raízes virtuais autorizadas, bloqueia UNC `\\server\share` e dispositivos `\\.\PhysicalDrive0`) e ***clamp* de `ParentDir` (`..`)** com testes unitários dedicados (`files::security_tests`). |

---

## Correções do Upstream Incluídas nesta Build (`v1.2.4` → `v1.2.6-rc.1`)
- **Desempenho e memória:** alocador `mimalloc`, descarte de *command lists* vazias (`#1230`), eliminação de chamadas redundantes de estado (`#1557`), caminho de *present* otimizado (`#1448`) e *seqlock* otimizado em `files.rs` / `regions.rs` / `finals.rs`.
- **Estabilidade GPU:** correção de *race condition* em readbacks (`#1774`), ordenação de *sparse unmaps* (`#2378`), barreiras inválidas (`#2389`), retenção de *fences* em filas (`#3033`), *sampler* em heap de views (`#3196`), dimensionamento de buffers RT (`#2282`), leitura de endereço DRED (`#2484`) e log do NVIDIA Shader Heap (`#2988`).
- **DLSS / Frame Generation:** correções Streamline (`#590`, `#617`, `#655`) e validação segura de `LARP_DLSS_PRESET` (`#1408`).
- **Áudio, Input e Segurança Upstream:** fallback de áudio espacial (`#3179`), isolamento de controles de voo (`#3212`), rejeição de URLs UNC `file://` em `media.rs` (`#2310`), resolução de `..` em `policy.rs` (`#2317`), validação de seções PE (`#3180`) e redação do caminho do usuário no `zip-logs` (`#3202`).

---

## Como Compilar Localmente
```powershell
# Requer Visual Studio 2022 Build Tools (C++ Desktop + Windows SDK com dxc.exe) e Rust
cargo test -p larp-hle files::security_tests
cargo build --release -p larp
```
O binário compilado sai em `target\release\larp.exe` e os shaders em `target\shader-replace\`.

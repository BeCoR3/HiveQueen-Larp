# Hive Queen — Hardened Fork of Larp (`v1.1.0`)

**Fork endurecido (*hardened*) e auditado** de [`larpcity/larp`](https://github.com/larpcity/larp) (e do projeto original **CNF**), mantendo todas as correções de bugs e melhorias de desempenho do upstream enquanto **remove e neutraliza todas as superfícies de risco de segurança** encontradas em auditoria forense.

> ### 🚀 Recomendado: Use com o [**Hive Queen Launcher**](https://github.com/BeCoR3/HiveQueen-Launcher)
> Recursos que foram **removidos da execução automática** neste fork por exigirem privilégios elevados ou carregamento externo arriscado — como **Perfil NVIDIA Shader Heap (`0x001ABC0F`)**, **DLLs oficiais NVIDIA DLSS / DLSS-G / Streamline**, **HDR10 (`LARP_HDR=1`)** e **MFG Unlocker para placas RTX 20/30** — podem ser configurados de forma **transparente, opcional e segura** pelo [**Hive Queen Launcher**](https://github.com/BeCoR3/HiveQueen-Launcher):
> - **Sem scripts `.bat` ocultos e sem manipulação do Windows Defender**;
> - **Validação obrigatória de assinatura Win32 Authenticode** (`NVIDIA Corporation` / `Microsoft WHQL`) ao baixar DLLs oficiais;
> - **Verificação criptográfica SHA-256** do `larp.exe`, dos shaders (`shader-replace`) e de qualquer DLL MFG opt-in antes de cada execução;
> - **Scanner automático pré-build** que bloqueia compilações se detectar novas brechas.

---

## Principais Mudanças de Segurança em Relação à Base (`larpcity/larp`)

| Superfície na Base | Ação no Fork `Hive Queen` |
|---|---|
| **9 scripts `.bat`** (incluindo exclusão do Windows Defender `Add-MpPreference` e elevação UAC) | **Todos removidos.** Substituídos pelos wrappers limpos `Play-SeriesS.cmd` / `Play-SeriesX.cmd` ou lançamento direto pelo [Hive Queen Launcher](https://github.com/BeCoR3/HiveQueen-Launcher). |
| **`/DELAYLOAD:winmm.dll`** (`apps/larp/build.rs`) | **Removido** (elimina *DLL sideloading* silencioso de `winmm.dll`). |
| **PEB.Ldr Spoofing** (`apps/larp/src/host_name.rs`) | **Neutralizado** (*no-op* seguro — o processo nunca mascara o próprio nome em memória). |
| **Auto-carregamento de `mods\` / `winmm.dll` / `MFGUnlocker.dll`** (`apps/larp/src/mods.rs`) | **Desativado por padrão.** Suporta apenas modo **Opt-In Transparente com Trava SHA-256** (`HIVEQUEEN_EXPLICIT_MFG_DLL` + `HIVEQUEEN_EXPLICIT_MFG_SHA256`) gerenciado pelo Hive Queen Launcher. |
| **Escrita no Driver NVIDIA** (`apps/larp/src/nvprofile.rs`) | **`larp.exe` é estritamente somente leitura.** Configuração opcional de Shader Heap (`0x001ABC0F`) é feita com consentimento explícito no Hive Queen Launcher via `System32\nvapi64.dll`. |
| **Carregamento aberto `LoadLibraryW`** (`dlss.rs`, `reflex.rs`, `aftermath.rs`, `pix/mod.rs`, `fence.rs`) | **Endurecido** para `LoadLibraryExW` com `LOAD_LIBRARY_SEARCH_SYSTEM32` / `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR`. |
| **Sandbox de Arquivos** (`crates/larp-hle/src/modules/files.rs`) | **Adicionado sandbox de escrita** (bloqueia escrita fora das raízes virtuais, UNC e dispositivos) + *clamp* de `..` + testes unitários (`files::security_tests`). |

📄 Veja o comparativo completo em **[`FORK_CHANGES.md`](FORK_CHANGES.md)** e a política de segurança em **[`SECURITY.md`](SECURITY.md)**.

---

## Download (Releases) e Compilação Reproduzível
- **Download pronto:** acesse a aba **[Releases](../../releases)** à direita para baixar `HiveQueen-Larp-<versão>-windows-x64.zip` + `SHA256SUMS.txt` (compilado automaticamente via **GitHub Actions** com *Build Provenance Attestation*).
- **Aviso sobre SmartScreen:** por ser um binário open-source sem certificado comercial EV, o Windows SmartScreen pode exibir aviso na primeira execução. Confira sempre o hash em `SHA256SUMS.txt` ou compile localmente a partir deste código-fonte:
  ```powershell
  cargo test -p larp-hle files::security_tests
  cargo test -p larp mods::tests
  cargo build --release -p larp
  ```

## Atalhos Úteis no Jogo
- **`F9`:** Painel de desempenho (FPS, frametime, VRAM).
- **`F10`:** Menu de configurações (DLSS/FSR, Frame Generation, Reflex, qualidade gráfica e idioma).
- **HDR10:** Portado do Darner (`LARP_HDR=1`, configurável com 1 clique no [Hive Queen Launcher](https://github.com/BeCoR3/HiveQueen-Launcher)).

---

## Créditos e Licença
- **Base upstream:** [`larpcity/larp`](https://github.com/larpcity/larp) (commit base `0605797` / `v1.3.1-rc.3+`) e projeto original **CNF**. Todo o histórico de autores originais é preservado integralmente neste repositório.
- **HDR10 (`hdr.rs`):** Portado de **Darner** (`GPL-3.0-or-later`).
- **Licença:** GNU General Public License v3.0 or later (**`GPL-3.0-or-later`**) — veja [`LICENSE`](LICENSE).

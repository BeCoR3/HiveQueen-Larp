# Changelog — HiveQueen-Larp (Hardened Fork)

## [v1.1.1] - 2026-12-10
### Mudanças e Correções
- **Isolamento Total de Dados (`%LOCALAPPDATA%\HiveQueen-Larp`):** alterado o diretório padrão interno em `crates/larp-core/src/config.rs` de `larp` para `HiveQueen-Larp`, garantindo que este fork nunca sobrescreva cache, configurações ou dados do `larpcity/larp` original.

### O que muda para usar
- Recomendado usar junto com o **Hive Queen Launcher v2.1.0+**, que gerencia automaticamente a pasta isolada `%LOCALAPPDATA%\HiveQueen-Larp` e o cofre compartilhado de saves.

---

## [v1.1.0] - 2026-12-10
### Mudanças e Correções
- Sincronizadas correções de GPU, pipeline e áudio da base upstream (`larpcity/larp` v1.3.x) mantendo **0 brechas de segurança**.
- Endurecido `LoadLibraryW` em `crates/larp-gpu/src/fence.rs` para `LoadLibraryExW(..., LOAD_LIBRARY_SEARCH_SYSTEM32)`.
- Mantidos todos os bloqueios de segurança: zero scripts `.bat`, `nvprofile.rs` somente leitura, sem `PEB.Ldr` spoofing, sem autoload silencioso de DLLs não verificadas e sandbox de escrita em `files.rs`.

### O que muda para usar
- Para instalar DLSS / Frame Generation / Streamline ou aplicar o Perfil NVIDIA Shader Heap (`0x001ABC0F`) com segurança, utilize as opções transparentes dentro do **[Hive Queen Launcher](https://github.com/BeCoR3/HiveQueen-Launcher)**.

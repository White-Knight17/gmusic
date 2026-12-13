# Setup en una máquina nueva — G Music

> Guía para clonar y correr el proyecto sin empezar de cero. Proyecto: Tauri 2 + Rust + Angular 22, Linux.

## 1. Requisitos del sistema (Fedora/Nobara)

```bash
sudo dnf install -y pkg-config gcc gcc-c++ make cargo rustfmt clippy \
  webkit2gtk4.1-devel gtk3-devel alsa-lib-devel libsoup3-devel
```

Para empaquetar: `rpm-build` (rpm), `dpkg` (deb), `patchelf` (AppImage) — ver
[BUILD.md](BUILD.md).

- Debian/Ubuntu equivalente: `pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libasound2-dev`
- Verificación: `pkg-config --exists webkit2gtk-4.1 && pkg-config --exists gtk+-3.0 && pkg-config --exists alsa && echo OK`

## 2. Toolchain

| Herramienta | Versión usada | Nota |
|---|---|---|
| Rust | 1.99 (edition 2024) | `cargo`, `rustc` |
| Node.js | **≥ 22.22.3** (probado 22.23.1) | runtime de `ng`, vitest y Playwright (Angular CLI 22 lo exige) |
| bun | **1.4.5** | gestor de paquetes y script runner (`bun install`, `bun.lock` es el único lockfile) |
| npm | 10.x | sólo lo usa el `beforeBuildCommand` de `tauri.conf.json` (`npm run build`); no instala nada |
| ffmpeg | opcional | necesario para opus/wma/ape/ofr/tta/spx/mpc (fallback de decode) |

Instalación de bun sin root con el instalador oficial, fijando la versión:
`curl -fsSL https://bun.sh/install | bash -s "bun-v1.4.5"` (el primer argumento del
instalador es el tag; comprobá con `bun --version` que diga `1.4.5`).

## 3. Clonar y correr

```bash
git clone https://github.com/White-Knight17/gmusic.git
cd gmusic
bun install
bun run tauri dev
```

## 4. Verificación (lo mismo que corre el CI)

```bash
bun run build                                                  # Angular production build
bun run test                                                   # unit tests Angular (vitest)
cd src-tauri && cargo test                                     # lib + integración de audio
cd src-tauri && cargo clippy --all-targets -- -D warnings       # mismo gate que CI
```

Los tests de audio real (`audio_smoke`, `audio_diag`, `audio_tokio_ctx`, `audio_transcode_fallback`) requieren dispositivo de audio y ffmpeg; corren en local, **no en CI** (CI usa `cargo test --lib` + clippy).

## 5. Notas de entorno (importantes)

- **NVIDIA + Wayland**: el renderer lo decide `src-tauri/src/renderer.rs`
  (`renderer::apply()`, antes de que WebKit inicialice) y no `main.rs`. En el
  driver propietario de NVIDIA + Wayland pinta Skia en CPU y compone la GPU
  (`WEBKIT_SKIA_ENABLE_CPU_RENDERING=1`), porque ese driver filtra una fence
  dma-buf por frame pintado; el modo **seguro**
  (`WEBKIT_DISABLE_DMABUF_RENDERER=1` + `WEBKIT_DISABLE_COMPOSITING_MODE=1`) es
  la escotilla, y es el único que no crea ninguna. Detalle y medición:
  `docs/RENDERING.md`.
- **Config del usuario**: `~/.config/io.github.whiteknight17.gmusic/` (`config.json` 0600, `servers.json`, `playlists.json`, `smart_playlists.json`, `podcasts.json`, `podcast_progress.json`, `podcast_cache.json`, `inbox.json`, `organize_last.json`, `ratings.json`).
- **CI/CD**: `.github/workflows/{ci,release}.yml`; el release usa git+python (sin `cog`); el runner self-hosted wipes el workspace → `CARGO_TARGET_DIR` persistente.

## 6. Estructura del repo

- `AGENTS.md` — brief canónico para agentes (arquitectura, reglas, evidencia REA)
- `docs/SETUP.md` (este archivo) · `docs/BUILD.md` · `docs/ROADMAP.md` · `docs/USER-GUIDE.md`
- `src-tauri/src/` — `subsonic.rs`, `player.rs`, `library.rs`, `config.rs`, `profiles.rs`, `commands.rs`, `playlists_local.rs`, `ratings.rs`, `inbox.rs`, `file_ops.rs`, `tags_editor.rs`, `organize.rs`, `podcasts.rs`
- `src/app/` — `api/` (player, subsonic, local) + `views/` (connect, shell, library, artist, album, local, player, playlists, now-playing, explorer, inbox, radio, podcasts, favorites, settings)

## 7. Backup de seguridad

Antes de una purga de historia se generó: `~/musicbeebeat-backup-20261106-161906.bundle` (13 MB, todas las refs). Restaurar: `git clone <bundle> repo-restaurado`.

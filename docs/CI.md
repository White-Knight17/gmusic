# CI / release en GitHub Actions — estado y requisitos

> Este archivo existe porque un release no puede depender de la memoria de
> nadie. Si tocás `.github/workflows/`, releé esto. El contrato de release está
> en [RELEASE_WORKFLOW.md](../RELEASE_WORKFLOW.md).

## Jobs

| Job | Cuándo | Qué hace | Falla el release si falla |
|---|---|---|---|
| `ci / frontend` | push/PR a `main` | `bun install --frozen-lockfile`, build Angular, vitest, y los dos self-tests de compuertas (`flatpak/tests/version-check-test.sh`, `check-appimage-libs.sh --self-test`) | **sí** (bloquea el merge) |
| `ci / rust` | push/PR a `main` | apt deps + sanity pkg-config, `cargo test --lib`, clippy `-D warnings`, `cargo build` | **sí** (bloquea el merge) |
| `release / release` | push de tag `v*` (o `workflow_dispatch` con el tag) | Version gate → `tauri build --bundles rpm,appimage,deb` → reempaque del AppImage sin librerías → compuerta de librerías → `.tar.gz`+`.sig`+`latest.json` → Flatpak (best effort) → `gh release` draft → upload → publish | es el release mismo |

## Qué NO corre el CI (deliberado)

- **e2e (Playwright)**: no está en CI todavía; es un ítem de roadmap
  (`docs/ROADMAP.md`). Local: `bun run e2e`.
- **Tests de audio de hardware** (`tests/audio_*`): necesitan dispositivo de
  sonido real y los runners hosted no tienen. Local: `cargo test` (serializados
  por `AUDIO_MUTEX` en `tests/common`), y los de campo con
  `MBB_TEST_FLAC=<path>`.
- **Flatpak en `ci`**: el gate de metadatos corre como self-test con fixtures
  sintéticos; la bajada del SDK (≈1–2 GB) sólo ocurre en el job `release`, y es
  best-effort.

## Provisioning: lo hace el workflow

En `ubuntu-latest` no hay runner propio que mantener: cada job instala lo suyo.
Esto es lo que los workflows piden, para que un fallo de apt se lea como tal:

| Qué | Quién lo pone | Nota |
|---|---|---|
| bun **1.4.5** | `oven-sh/setup-bun@v2` | gestor de paquetes y script runner; `bun.lock` es el único lockfile |
| Node **22.22.3** | `actions/setup-node@v4` | runtime de `ng`, vitest y del `beforeBuildCommand` de tauri (`npm run build`); sin `cache:` (setup-node sólo cachea npm/yarn/pnpm y no hay `package-lock.json`) |
| Rust stable + clippy | `dtolnay/rust-toolchain@stable` (`components: clippy` en `ci`) | el gate de clippy es duro: si el componente falta, **falla el job** (decisión registrada abajo) |
| `pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libasound2-dev` | `apt-get` en `ci / rust` | los tres nombres que resuelve `pkg-config --exists webkit2gtk-4.1 / gtk+-3.0 / alsa` |
| `rpm patchelf dpkg-dev` (+ appindicator y fuse con fallback) | `apt-get` en `release` | ver abajo |

Nombres Debian/Ubuntu que estos workflows usan (la versión en Fedora entre
paréntesis, para el build local):

```
libwebkit2gtk-4.1-dev   (webkit2gtk4.1-devel)
libgtk-3-dev            (gtk3-devel)
libasound2-dev          (alsa-lib-devel)
libayatana-appindicator3-dev   (libappindicator-gtk3-devel)   # o libappindicator3-dev
rpm → rpmbuild          (rpm-build)
patchelf                (patchelf)
libfuse2 | libfuse2t64  (fuse-libs)    # Ubuntu 24.04 renombró en la transición t64
dpkg-dev → dpkg-deb     (dpkg dpkg-dev)  # sólo hace falta para generar .deb
```

El bundler de tauri detecta appindicator por **pkg-config**: sin el `-dev` falla
con "Can't detect any librería appindicator" aunque la librería de runtime esté.
Por eso el paso de apt prueba los dos nombres de paquete y sigue con warning si
ninguno existe (entonces el bundle appimage/rpm falla con su error real, no con
uno críptico).

## Claves de caché

- `ci / rust` cachea `~/.cargo/registry` + `~/.cargo/git` con `actions/cache@v4`,
  keyed por `src-tauri/Cargo.lock`. El `target/` de un runner hosted no
  persiste entre runs: la primera compilación release del job `release` es fría
  (10–20 min) y eso es aceptado.
- Bun usa su propio store (`~/.bun/install/cache`); cachearlo es una mejora
  pendiente, no un requisito.

## Secrets (repo → Settings → Secrets and variables → Actions)

| Secret | Quién lo consume | Sin él |
|---|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | job `release` (build + `tauri signer sign`) | `createUpdaterArtifacts` hace fallar el build a propósito; sin firma la app no instala updates |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | job `release` | la clave no se descifra, el firmado falla igual |

Los dos **nunca se imprimen**: viajan como variables de entorno de los pasos que
los necesitan, y el tag entra al script del firmado por entorno también
(interpolarlo en el cuerpo del step correría sus caracteres antes de cualquier
quote, en un paso que tiene las credenciales). La clave pública no es secret:
`src-tauri/tauri.conf.json` (`plugins.updater.pubkey`) y `src/updates.rs`
(`UPDATER_PUBKEY`), igualadas por un test. La publicación usa el `GITHUB_TOKEN`
del workflow (`permissions: contents: write`): no hay token personal en ningún
side.

## El gate de clippy: hard, no silencioso

Historia: cuando el gate podía omitirse con un `::warning::`, siete items muertos
(`save_cache`, `CoverCache::clear/is_empty/len`, `LibraryDb::count`,
`library_db::report`, `Player::audio_failed`) viajaron a un release sin que
ningún lint los frenara. **Decisión tomada: si clippy no está, el job falla.**
Con `dtolnay/rust-toolchain@stable` + `components: clippy` el caso no debería
existir, pero el step lo verifica igual.

Local, antes de pushear:

```bash
cargo clippy --all-targets -- -D warnings   # en src-tauri/
```

## Checklist antes de cada release

1. `ci` verde en `main` (frontend + rust).
2. Los seis archivos de versión sincronizados con el tag nuevo + entrada de
   `CHANGELOG.md` + `scripts/flatpak-version-check.sh --write` (RELEASE_WORKFLOW.md §1).
3. `git tag -a vX.Y.Z && git push origin main vX.Y.Z` → corre el workflow.
4. Verificar el release publicado: `G-Music-<v>-1.x86_64.rpm`,
   `G-Music_<v>_amd64.deb`, `G-Music_<v>_amd64.AppImage`,
   `G-Music_<v>_amd64.AppImage.tar.gz` + `.sig`, `latest.json` y
   `gmusic.flatpak` (si el runner tenía flatpak).
5. Prueba de humo del updater: con la versión anterior instalada como AppImage,
   el chip de la status bar debe ofrecer *Update to vX.Y.Z* y completar.

## Errores ya vistos y su causa

| Síntoma | Causa | Fix |
|---|---|---|
| `Can't detect any appindicator library` | falta el paquete `-dev` (pkg-config no lo ve) | el paso de apt del job `release` (nombres arriba) |
| Release publicado sin assets | el job falló antes de publicar (falla cerrado, por diseño) | re-run del workflow con el mismo tag vía `workflow_dispatch` — re-sube con `--clobber` y publica |
| `::error::tag vX.Y.Z does not match the version files` | el commit del tag no sincronizó `package.json`/`tauri.conf.json`/`Cargo.toml` | el paso 2 del checklist; el workflow no reescribe esos archivos |
| `::error::missing required artifact …` | el bundle no produjo alguno de los seis (típicamente: sin secrets de firma) | configurar los secrets y re-run |
| `::warning::gmusic.flatpak was not built` | runner sin flatpak o bajada del SDK caída | el release sale sin Flatpak; se genera a mano con `bash flatpak/build.sh` y se adjunta desde la página del release |
| `flatpak-builder` no encuentra `org.gnome.Sdk//51` | SDK no instalado | el paso *Flatpak toolchain* lo instala de flathub; si la red lo traba, re-run |
| El job `release` falla en *Metadata gate* (`flatpak-version-check.sh --check`) | el metainfo no quedó sincronizado con `tauri.conf.json` | `bash scripts/flatpak-version-check.sh --write` en el commit del bump |

## Notas de conveniencia (aplican a bun en cualquier máquina)

- **Sin `--` de passthrough**: `bun run` ya reenvía todo lo que sigue al nombre
  del script, así que la forma correcta es
  `bun run tauri build --bundles rpm,appimage,deb`. Con `-- --bundles …` el CLI
  de tauri recibe un `--` literal y manda sus flags a cargo. La única excepción
  es un flag pegado al nombre del script (`bun run tauri -- --version`), que bun
  descarta.
- El `beforeBuildCommand`/`beforeDevCommand` de `src-tauri/tauri.conf.json` sigue
  diciendo `npm run build` / `npm run start`. No se tocó `src-tauri/`: funciona
  porque Node (con su npm) sigue instalado y `npm run` no instala nada.
- Alternativa manual al setup action de bun (cualquier máquina, mismo pin):
  `curl -fsSL https://bun.sh/install | bash -s "bun-v1.4.5"`.

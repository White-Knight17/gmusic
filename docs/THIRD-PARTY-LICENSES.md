# Licencias de terceros

G-Music es **propietario** (su texto está en [LICENSE](../LICENSE)), pero se apoya en
componentes de terceros que conservan **su propia licencia**. Este documento dice, para
cada uno, qué versión se resolvió y bajo qué licencia se distribuye.

Estado de esta copia del archivo: **621 componentes** (609 crates de Rust, 12 paquetes npm),
**1 sin licencia declarada**.

No se reproducen los textos de licencia: el identificador (tal como lo declara el
paquete) más su origen en crates.io/npm son la atribución base. Los textos completos se
consiguen en esa misma URL, y los de Rust viajan en el registro local de cargo
(`~/.cargo/registry/src/`).

## Cómo se regenera

La tabla de crates sale del grafo resuelto por `cargo metadata`, no se escribe a mano.
Desde la raíz del repositorio, estas dos corridas son la fuente exacta de las tablas de
abajo (TSV: nombre, versión, licencia, origen):

```bash
cd src-tauri
cargo metadata --format-version 1   | python3 -c 'import json,sys
d=json.load(sys.stdin)
for p in sorted(d["packages"], key=lambda p: (p["name"].lower(), p["version"])):
    print("%s\t%s\t%s\t%s" % (p["name"], p["version"], p.get("license") or "NOASSERTION",
          "https://crates.io/crates/%s/%s" % (p["name"], p["version"]) if p.get("source") else "este repositorio"))'
```

Los paquetes npm se leen del `package.json` instalado en `node_modules/`, así que la
versión es la que realmente se usa en el build, no la del rango del `package.json` raíz:

```bash
cd ..   # raíz del repositorio
python3 -c 'import json
deps = json.load(open("package.json"))["dependencies"]
for name in sorted(deps):
    j = json.load(open("node_modules/%s/package.json" % name))
    lic = j.get("license")
    if isinstance(lic, dict):
        lic = lic.get("type")
    print("%s\t%s\t%s" % (j["name"], j["version"], lic or "NOASSERTION"))'
```

Si un paquete no declara licencia, la salida dice `NOASSERTION`: se lista igual y no se
adivina.

## Resumen

Conteo por expresión de licencia, tal como la declara cada paquete — sin normalizar, así
que `MIT OR Apache-2.0` y `Apache-2.0 OR MIT` son la misma elección legal pero se cuentan
por separado, y las formas viejas con `/` (equivalente a `OR` en Cargo) quedan verbatim.

| Licencia declarada | Componentes | Rust | npm |
|---|---:|---:|---:|
| `MIT OR Apache-2.0` | 274 | 271 | 3 |
| `MIT` | 136 | 130 | 6 |
| `Apache-2.0 OR MIT` | 56 | 55 | 1 |
| `Zlib OR Apache-2.0 OR MIT` | 22 | 22 | 0 |
| `MIT/Apache-2.0` | 21 | 21 | 0 |
| `MPL-2.0` | 21 | 21 | 0 |
| `Unicode-3.0` | 18 | 18 | 0 |
| `Unlicense OR MIT` | 10 | 10 | 0 |
| `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | 5 | 5 | 0 |
| `ISC` | 5 | 5 | 0 |
| `MIT OR Apache-2.0 OR Zlib` | 5 | 5 | 0 |
| `Apache-2.0` | 4 | 3 | 1 |
| `Apache-2.0/MIT` | 4 | 4 | 0 |
| `BSD-3-Clause` | 4 | 4 | 0 |
| `Apache-2.0 OR ISC OR MIT` | 3 | 3 | 0 |
| `(MIT OR Apache-2.0) AND Unicode-3.0` | 2 | 2 | 0 |
| `BSD-2-Clause OR Apache-2.0 OR MIT` | 2 | 2 | 0 |
| `BSD-3-Clause OR Apache-2.0` | 2 | 2 | 0 |
| `BSD-3-Clause OR MIT OR Apache-2.0` | 2 | 2 | 0 |
| `CC0-1.0 OR MIT-0 OR Apache-2.0` | 2 | 2 | 0 |
| `CDLA-Permissive-2.0` | 2 | 2 | 0 |
| `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | 2 | 2 | 0 |
| `MIT OR Zlib OR Apache-2.0` | 2 | 2 | 0 |
| `Unlicense/MIT` | 2 | 2 | 0 |
| `Zlib` | 2 | 2 | 0 |
| `(Apache-2.0 OR MIT) AND BSD-3-Clause` | 1 | 1 | 0 |
| `0BSD` | 1 | 0 | 1 |
| `0BSD OR MIT OR Apache-2.0` | 1 | 1 | 0 |
| `Apache-2.0 / MIT` | 1 | 1 | 0 |
| `Apache-2.0 AND ISC` | 1 | 1 | 0 |
| `Apache-2.0 AND MIT` | 1 | 1 | 0 |
| `Apache-2.0 OR BSL-1.0` | 1 | 1 | 0 |
| `Apache-2.0 WITH LLVM-exception` | 1 | 1 | 0 |
| `BSD-2-Clause OR MIT OR Apache-2.0` | 1 | 1 | 0 |
| `BSD-3-Clause AND MIT` | 1 | 1 | 0 |
| `BSD-3-Clause/MIT` | 1 | 1 | 0 |
| `CC0-1.0` | 1 | 1 | 0 |
| `NOASSERTION` | 1 | 1 | 0 |
| **Total** | **621** | **609** | **12** |

## Crates de Rust

Son los 609 paquetes del grafo resuelto en `src-tauri/Cargo.lock`, incluido el crate de
este proyecto (`g-music`), que es el único sin campo `license` en su `Cargo.toml`.

| Crate | Versión | Licencia | Origen |
|---|---|---|---|
| `adler2` | 2.0.1 | `0BSD OR MIT OR Apache-2.0` | https://crates.io/crates/adler2/2.0.1 |
| `aho-corasick` | 1.1.5 | `Unlicense OR MIT` | https://crates.io/crates/aho-corasick/1.1.5 |
| `alloc-no-stdlib` | 3.0.0 | `BSD-3-Clause` | https://crates.io/crates/alloc-no-stdlib/3.0.0 |
| `alloc-stdlib` | 0.3.0 | `BSD-3-Clause` | https://crates.io/crates/alloc-stdlib/0.3.0 |
| `alsa` | 0.9.1 | `Apache-2.0/MIT` | https://crates.io/crates/alsa/0.9.1 |
| `alsa-sys` | 0.3.1 | `MIT` | https://crates.io/crates/alsa-sys/0.3.1 |
| `android_system_properties` | 0.1.6 | `MIT OR Apache-2.0` | https://crates.io/crates/android_system_properties/0.1.6 |
| `anyhow` | 1.0.104 | `MIT OR Apache-2.0` | https://crates.io/crates/anyhow/1.0.104 |
| `arrayvec` | 0.7.8 | `MIT OR Apache-2.0` | https://crates.io/crates/arrayvec/0.7.8 |
| `assert-json-diff` | 2.0.2 | `MIT` | https://crates.io/crates/assert-json-diff/2.0.2 |
| `async-broadcast` | 0.7.2 | `MIT OR Apache-2.0` | https://crates.io/crates/async-broadcast/0.7.2 |
| `async-channel` | 2.5.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/async-channel/2.5.0 |
| `async-executor` | 1.14.1 | `Apache-2.0 OR MIT` | https://crates.io/crates/async-executor/1.14.1 |
| `async-io` | 2.6.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/async-io/2.6.0 |
| `async-lock` | 3.5.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/async-lock/3.5.0 |
| `async-process` | 2.5.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/async-process/2.5.0 |
| `async-recursion` | 1.2.0 | `MIT OR Apache-2.0` | https://crates.io/crates/async-recursion/1.2.0 |
| `async-signal` | 0.2.14 | `Apache-2.0 OR MIT` | https://crates.io/crates/async-signal/0.2.14 |
| `async-task` | 4.7.1 | `Apache-2.0 OR MIT` | https://crates.io/crates/async-task/4.7.1 |
| `async-trait` | 0.1.92 | `MIT OR Apache-2.0` | https://crates.io/crates/async-trait/0.1.92 |
| `atk` | 0.18.2 | `MIT` | https://crates.io/crates/atk/0.18.2 |
| `atk-sys` | 0.18.2 | `MIT` | https://crates.io/crates/atk-sys/0.18.2 |
| `atomic-waker` | 1.1.2 | `Apache-2.0 OR MIT` | https://crates.io/crates/atomic-waker/1.1.2 |
| `autocfg` | 1.5.1 | `Apache-2.0 OR MIT` | https://crates.io/crates/autocfg/1.5.1 |
| `base64` | 0.21.7 | `MIT OR Apache-2.0` | https://crates.io/crates/base64/0.21.7 |
| `base64` | 0.22.1 | `MIT OR Apache-2.0` | https://crates.io/crates/base64/0.22.1 |
| `base64` | 0.23.1 | `MIT OR Apache-2.0` | https://crates.io/crates/base64/0.23.1 |
| `bit-set` | 0.8.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/bit-set/0.8.0 |
| `bit-vec` | 0.8.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/bit-vec/0.8.0 |
| `bitflags` | 1.3.2 | `MIT/Apache-2.0` | https://crates.io/crates/bitflags/1.3.2 |
| `bitflags` | 2.13.2 | `MIT OR Apache-2.0` | https://crates.io/crates/bitflags/2.13.2 |
| `block-buffer` | 0.10.4 | `MIT OR Apache-2.0` | https://crates.io/crates/block-buffer/0.10.4 |
| `block-buffer` | 0.12.1 | `MIT OR Apache-2.0` | https://crates.io/crates/block-buffer/0.12.1 |
| `block2` | 0.6.2 | `MIT` | https://crates.io/crates/block2/0.6.2 |
| `blocking` | 1.7.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/blocking/1.7.0 |
| `brotli` | 9.1.1 | `BSD-3-Clause AND MIT` | https://crates.io/crates/brotli/9.1.1 |
| `brotli-decompressor` | 6.2.0 | `BSD-3-Clause/MIT` | https://crates.io/crates/brotli-decompressor/6.2.0 |
| `bs58` | 0.5.1 | `MIT/Apache-2.0` | https://crates.io/crates/bs58/0.5.1 |
| `bumpalo` | 3.20.3 | `MIT OR Apache-2.0` | https://crates.io/crates/bumpalo/3.20.3 |
| `bytemuck` | 1.25.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/bytemuck/1.25.2 |
| `byteorder` | 1.5.0 | `Unlicense OR MIT` | https://crates.io/crates/byteorder/1.5.0 |
| `byteorder-lite` | 0.1.0 | `Unlicense OR MIT` | https://crates.io/crates/byteorder-lite/0.1.0 |
| `bytes` | 1.12.1 | `MIT` | https://crates.io/crates/bytes/1.12.1 |
| `cairo-rs` | 0.18.5 | `MIT` | https://crates.io/crates/cairo-rs/0.18.5 |
| `cairo-sys-rs` | 0.18.2 | `MIT` | https://crates.io/crates/cairo-sys-rs/0.18.2 |
| `camino` | 1.2.6 | `MIT OR Apache-2.0` | https://crates.io/crates/camino/1.2.6 |
| `cargo-platform` | 0.1.9 | `MIT OR Apache-2.0` | https://crates.io/crates/cargo-platform/0.1.9 |
| `cargo_metadata` | 0.19.2 | `MIT` | https://crates.io/crates/cargo_metadata/0.19.2 |
| `cargo_toml` | 1.0.1 | `Apache-2.0 OR MIT` | https://crates.io/crates/cargo_toml/1.0.1 |
| `cc` | 1.11.0 | `MIT OR Apache-2.0` | https://crates.io/crates/cc/1.11.0 |
| `cesu8` | 1.1.0 | `Apache-2.0/MIT` | https://crates.io/crates/cesu8/1.1.0 |
| `cfb` | 0.14.0 | `MIT` | https://crates.io/crates/cfb/0.14.0 |
| `cfg-expr` | 0.15.8 | `MIT OR Apache-2.0` | https://crates.io/crates/cfg-expr/0.15.8 |
| `cfg-if` | 1.0.5 | `MIT OR Apache-2.0` | https://crates.io/crates/cfg-if/1.0.5 |
| `cfg_aliases` | 0.2.2 | `MIT` | https://crates.io/crates/cfg_aliases/0.2.2 |
| `chacha20` | 0.10.2 | `MIT OR Apache-2.0` | https://crates.io/crates/chacha20/0.10.2 |
| `chrono` | 0.4.45 | `MIT OR Apache-2.0` | https://crates.io/crates/chrono/0.4.45 |
| `combine` | 4.6.9 | `MIT` | https://crates.io/crates/combine/4.6.9 |
| `concurrent-queue` | 2.5.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/concurrent-queue/2.5.0 |
| `const-oid` | 0.10.3 | `Apache-2.0 OR MIT` | https://crates.io/crates/const-oid/0.10.3 |
| `constant_time_eq` | 0.6.2 | `CC0-1.0 OR MIT-0 OR Apache-2.0` | https://crates.io/crates/constant_time_eq/0.6.2 |
| `cookie` | 0.18.2 | `MIT OR Apache-2.0` | https://crates.io/crates/cookie/0.18.2 |
| `core-foundation` | 0.10.1 | `MIT OR Apache-2.0` | https://crates.io/crates/core-foundation/0.10.1 |
| `core-foundation` | 0.9.4 | `MIT OR Apache-2.0` | https://crates.io/crates/core-foundation/0.9.4 |
| `core-foundation-sys` | 0.8.7 | `MIT OR Apache-2.0` | https://crates.io/crates/core-foundation-sys/0.8.7 |
| `core-graphics` | 0.25.0 | `MIT OR Apache-2.0` | https://crates.io/crates/core-graphics/0.25.0 |
| `core-graphics-types` | 0.2.0 | `MIT OR Apache-2.0` | https://crates.io/crates/core-graphics-types/0.2.0 |
| `core_detect` | 1.0.0 | `MIT/Apache-2.0` | https://crates.io/crates/core_detect/1.0.0 |
| `coreaudio-rs` | 0.13.0 | `MIT/Apache-2.0` | https://crates.io/crates/coreaudio-rs/0.13.0 |
| `cpal` | 0.16.0 | `Apache-2.0` | https://crates.io/crates/cpal/0.16.0 |
| `cpufeatures` | 0.2.17 | `MIT OR Apache-2.0` | https://crates.io/crates/cpufeatures/0.2.17 |
| `cpufeatures` | 0.3.1 | `MIT OR Apache-2.0` | https://crates.io/crates/cpufeatures/0.3.1 |
| `crc32fast` | 1.5.4 | `MIT OR Apache-2.0` | https://crates.io/crates/crc32fast/1.5.4 |
| `crossbeam-channel` | 0.5.17 | `MIT OR Apache-2.0` | https://crates.io/crates/crossbeam-channel/0.5.17 |
| `crossbeam-utils` | 0.8.23 | `MIT OR Apache-2.0` | https://crates.io/crates/crossbeam-utils/0.8.23 |
| `crypto-common` | 0.1.7 | `MIT OR Apache-2.0` | https://crates.io/crates/crypto-common/0.1.7 |
| `crypto-common` | 0.2.2 | `MIT OR Apache-2.0` | https://crates.io/crates/crypto-common/0.2.2 |
| `cssparser` | 0.37.0 | `MPL-2.0` | https://crates.io/crates/cssparser/0.37.0 |
| `cssparser-macros` | 0.7.1 | `MPL-2.0` | https://crates.io/crates/cssparser-macros/0.7.1 |
| `ctor` | 1.0.13 | `Apache-2.0 OR MIT` | https://crates.io/crates/ctor/1.0.13 |
| `darling` | 0.24.1 | `MIT` | https://crates.io/crates/darling/0.24.1 |
| `darling_core` | 0.24.1 | `MIT` | https://crates.io/crates/darling_core/0.24.1 |
| `darling_macro` | 0.24.1 | `MIT` | https://crates.io/crates/darling_macro/0.24.1 |
| `dasp_sample` | 0.11.0 | `MIT OR Apache-2.0` | https://crates.io/crates/dasp_sample/0.11.0 |
| `data-encoding` | 2.11.1 | `MIT` | https://crates.io/crates/data-encoding/2.11.1 |
| `dbus` | 0.9.12 | `Apache-2.0/MIT` | https://crates.io/crates/dbus/0.9.12 |
| `deadpool` | 0.12.3 | `MIT OR Apache-2.0` | https://crates.io/crates/deadpool/0.12.3 |
| `deadpool-runtime` | 0.1.4 | `MIT OR Apache-2.0` | https://crates.io/crates/deadpool-runtime/0.1.4 |
| `defmt` | 1.2.0 | `MIT OR Apache-2.0` | https://crates.io/crates/defmt/1.2.0 |
| `defmt-macros` | 1.2.0 | `MIT OR Apache-2.0` | https://crates.io/crates/defmt-macros/1.2.0 |
| `defmt-parser` | 1.1.0 | `MIT OR Apache-2.0` | https://crates.io/crates/defmt-parser/1.1.0 |
| `deranged` | 0.5.9 | `MIT OR Apache-2.0` | https://crates.io/crates/deranged/0.5.9 |
| `derive_more` | 2.1.1 | `MIT` | https://crates.io/crates/derive_more/2.1.1 |
| `derive_more-impl` | 2.1.1 | `MIT` | https://crates.io/crates/derive_more-impl/2.1.1 |
| `digest` | 0.10.7 | `MIT OR Apache-2.0` | https://crates.io/crates/digest/0.10.7 |
| `digest` | 0.11.3 | `MIT OR Apache-2.0` | https://crates.io/crates/digest/0.11.3 |
| `dirs` | 7.0.0 | `MIT OR Apache-2.0` | https://crates.io/crates/dirs/7.0.0 |
| `dirs-sys` | 0.5.0 | `MIT OR Apache-2.0` | https://crates.io/crates/dirs-sys/0.5.0 |
| `dispatch2` | 0.3.1 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/dispatch2/0.3.1 |
| `displaydoc` | 0.2.7 | `MIT OR Apache-2.0` | https://crates.io/crates/displaydoc/0.2.7 |
| `dlopen2` | 0.8.2 | `MIT` | https://crates.io/crates/dlopen2/0.8.2 |
| `dlopen2_derive` | 0.4.3 | `MIT` | https://crates.io/crates/dlopen2_derive/0.4.3 |
| `dom_query` | 0.28.0 | `MIT` | https://crates.io/crates/dom_query/0.28.0 |
| `dpi` | 0.1.2 | `Apache-2.0 AND MIT` | https://crates.io/crates/dpi/0.1.2 |
| `dtoa` | 1.0.11 | `MIT OR Apache-2.0` | https://crates.io/crates/dtoa/1.0.11 |
| `dtoa-short` | 0.3.5 | `MPL-2.0` | https://crates.io/crates/dtoa-short/0.3.5 |
| `dunce` | 1.0.5 | `CC0-1.0 OR MIT-0 OR Apache-2.0` | https://crates.io/crates/dunce/1.0.5 |
| `dyn-clone` | 1.0.20 | `MIT OR Apache-2.0` | https://crates.io/crates/dyn-clone/1.0.20 |
| `embed-resource` | 3.0.12 | `MIT` | https://crates.io/crates/embed-resource/3.0.12 |
| `embed_plist` | 1.2.2 | `MIT OR Apache-2.0` | https://crates.io/crates/embed_plist/1.2.2 |
| `encoding_rs` | 0.8.44 | `(Apache-2.0 OR MIT) AND BSD-3-Clause` | https://crates.io/crates/encoding_rs/0.8.44 |
| `endi` | 1.1.1 | `MIT` | https://crates.io/crates/endi/1.1.1 |
| `enumflags2` | 0.7.12 | `MIT OR Apache-2.0` | https://crates.io/crates/enumflags2/0.7.12 |
| `enumflags2_derive` | 0.7.12 | `MIT OR Apache-2.0` | https://crates.io/crates/enumflags2_derive/0.7.12 |
| `equivalent` | 1.0.3 | `Apache-2.0 OR MIT` | https://crates.io/crates/equivalent/1.0.3 |
| `erased-serde` | 0.4.11 | `MIT OR Apache-2.0` | https://crates.io/crates/erased-serde/0.4.11 |
| `errno` | 0.3.14 | `MIT OR Apache-2.0` | https://crates.io/crates/errno/0.3.14 |
| `event-listener` | 5.4.2 | `Apache-2.0 OR MIT` | https://crates.io/crates/event-listener/5.4.2 |
| `event-listener-strategy` | 0.5.4 | `Apache-2.0 OR MIT` | https://crates.io/crates/event-listener-strategy/0.5.4 |
| `extended` | 0.1.0 | `MIT` | https://crates.io/crates/extended/0.1.0 |
| `fallible-iterator` | 0.3.0 | `MIT/Apache-2.0` | https://crates.io/crates/fallible-iterator/0.3.0 |
| `fallible-streaming-iterator` | 0.1.9 | `MIT/Apache-2.0` | https://crates.io/crates/fallible-streaming-iterator/0.1.9 |
| `fastrand` | 2.5.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/fastrand/2.5.0 |
| `fdeflate` | 0.3.7 | `MIT OR Apache-2.0` | https://crates.io/crates/fdeflate/0.3.7 |
| `field-offset` | 0.3.6 | `MIT OR Apache-2.0` | https://crates.io/crates/field-offset/0.3.6 |
| `filetime` | 0.2.30 | `MIT/Apache-2.0` | https://crates.io/crates/filetime/0.2.30 |
| `find-msvc-tools` | 0.1.15 | `MIT OR Apache-2.0` | https://crates.io/crates/find-msvc-tools/0.1.15 |
| `flate2` | 1.1.10 | `MIT OR Apache-2.0` | https://crates.io/crates/flate2/1.1.10 |
| `fnv` | 1.0.7 | `Apache-2.0 / MIT` | https://crates.io/crates/fnv/1.0.7 |
| `foldhash` | 0.2.0 | `Zlib` | https://crates.io/crates/foldhash/0.2.0 |
| `foreign-types` | 0.5.0 | `MIT/Apache-2.0` | https://crates.io/crates/foreign-types/0.5.0 |
| `foreign-types-macros` | 0.2.4 | `MIT/Apache-2.0` | https://crates.io/crates/foreign-types-macros/0.2.4 |
| `foreign-types-shared` | 0.3.1 | `MIT/Apache-2.0` | https://crates.io/crates/foreign-types-shared/0.3.1 |
| `form_urlencoded` | 1.2.2 | `MIT OR Apache-2.0` | https://crates.io/crates/form_urlencoded/1.2.2 |
| `futures` | 0.3.34 | `MIT OR Apache-2.0` | https://crates.io/crates/futures/0.3.34 |
| `futures-channel` | 0.3.34 | `MIT OR Apache-2.0` | https://crates.io/crates/futures-channel/0.3.34 |
| `futures-core` | 0.3.34 | `MIT OR Apache-2.0` | https://crates.io/crates/futures-core/0.3.34 |
| `futures-executor` | 0.3.34 | `MIT OR Apache-2.0` | https://crates.io/crates/futures-executor/0.3.34 |
| `futures-io` | 0.3.34 | `MIT OR Apache-2.0` | https://crates.io/crates/futures-io/0.3.34 |
| `futures-lite` | 2.6.1 | `Apache-2.0 OR MIT` | https://crates.io/crates/futures-lite/2.6.1 |
| `futures-macro` | 0.3.34 | `MIT OR Apache-2.0` | https://crates.io/crates/futures-macro/0.3.34 |
| `futures-sink` | 0.3.34 | `MIT OR Apache-2.0` | https://crates.io/crates/futures-sink/0.3.34 |
| `futures-task` | 0.3.34 | `MIT OR Apache-2.0` | https://crates.io/crates/futures-task/0.3.34 |
| `futures-util` | 0.3.34 | `MIT OR Apache-2.0` | https://crates.io/crates/futures-util/0.3.34 |
| `g-music` | 3.9.4 | `NOASSERTION` | este repositorio |
| `gdk` | 0.18.2 | `MIT` | https://crates.io/crates/gdk/0.18.2 |
| `gdk-pixbuf` | 0.18.5 | `MIT` | https://crates.io/crates/gdk-pixbuf/0.18.5 |
| `gdk-pixbuf-sys` | 0.18.0 | `MIT` | https://crates.io/crates/gdk-pixbuf-sys/0.18.0 |
| `gdk-sys` | 0.18.2 | `MIT` | https://crates.io/crates/gdk-sys/0.18.2 |
| `gdkwayland-sys` | 0.18.2 | `MIT` | https://crates.io/crates/gdkwayland-sys/0.18.2 |
| `gdkx11` | 0.18.2 | `MIT` | https://crates.io/crates/gdkx11/0.18.2 |
| `gdkx11-sys` | 0.18.2 | `MIT` | https://crates.io/crates/gdkx11-sys/0.18.2 |
| `generic-array` | 0.14.7 | `MIT` | https://crates.io/crates/generic-array/0.14.7 |
| `getrandom` | 0.2.17 | `MIT OR Apache-2.0` | https://crates.io/crates/getrandom/0.2.17 |
| `getrandom` | 0.3.4 | `MIT OR Apache-2.0` | https://crates.io/crates/getrandom/0.3.4 |
| `getrandom` | 0.4.3 | `MIT OR Apache-2.0` | https://crates.io/crates/getrandom/0.4.3 |
| `gio` | 0.18.4 | `MIT` | https://crates.io/crates/gio/0.18.4 |
| `gio-sys` | 0.18.1 | `MIT` | https://crates.io/crates/gio-sys/0.18.1 |
| `glib` | 0.18.5 | `MIT` | https://crates.io/crates/glib/0.18.5 |
| `glib-macros` | 0.18.5 | `MIT` | https://crates.io/crates/glib-macros/0.18.5 |
| `glib-sys` | 0.18.1 | `MIT` | https://crates.io/crates/glib-sys/0.18.1 |
| `glob` | 0.3.4 | `MIT OR Apache-2.0` | https://crates.io/crates/glob/0.3.4 |
| `gobject-sys` | 0.18.0 | `MIT` | https://crates.io/crates/gobject-sys/0.18.0 |
| `gtk` | 0.18.2 | `MIT` | https://crates.io/crates/gtk/0.18.2 |
| `gtk-sys` | 0.18.2 | `MIT` | https://crates.io/crates/gtk-sys/0.18.2 |
| `gtk3-macros` | 0.18.2 | `MIT` | https://crates.io/crates/gtk3-macros/0.18.2 |
| `h2` | 0.4.20 | `MIT` | https://crates.io/crates/h2/0.4.20 |
| `hashbrown` | 0.12.3 | `MIT OR Apache-2.0` | https://crates.io/crates/hashbrown/0.12.3 |
| `hashbrown` | 0.17.1 | `MIT OR Apache-2.0` | https://crates.io/crates/hashbrown/0.17.1 |
| `hashlink` | 0.12.2 | `MIT OR Apache-2.0` | https://crates.io/crates/hashlink/0.12.2 |
| `heck` | 0.4.1 | `MIT OR Apache-2.0` | https://crates.io/crates/heck/0.4.1 |
| `heck` | 0.5.0 | `MIT OR Apache-2.0` | https://crates.io/crates/heck/0.5.0 |
| `hermit-abi` | 0.5.3 | `MIT OR Apache-2.0` | https://crates.io/crates/hermit-abi/0.5.3 |
| `hex` | 0.4.3 | `MIT OR Apache-2.0` | https://crates.io/crates/hex/0.4.3 |
| `html5ever` | 0.39.0 | `MIT OR Apache-2.0` | https://crates.io/crates/html5ever/0.39.0 |
| `http` | 1.5.0 | `MIT OR Apache-2.0` | https://crates.io/crates/http/1.5.0 |
| `http-body` | 1.1.0 | `MIT` | https://crates.io/crates/http-body/1.1.0 |
| `http-body-util` | 0.1.5 | `MIT` | https://crates.io/crates/http-body-util/0.1.5 |
| `httparse` | 1.10.1 | `MIT OR Apache-2.0` | https://crates.io/crates/httparse/1.10.1 |
| `httpdate` | 1.0.3 | `MIT OR Apache-2.0` | https://crates.io/crates/httpdate/1.0.3 |
| `hybrid-array` | 0.4.15 | `MIT OR Apache-2.0` | https://crates.io/crates/hybrid-array/0.4.15 |
| `hyper` | 1.12.0 | `MIT` | https://crates.io/crates/hyper/1.12.0 |
| `hyper-rustls` | 0.27.10 | `Apache-2.0 OR ISC OR MIT` | https://crates.io/crates/hyper-rustls/0.27.10 |
| `hyper-util` | 0.1.21 | `MIT` | https://crates.io/crates/hyper-util/0.1.21 |
| `iana-time-zone` | 0.1.65 | `MIT OR Apache-2.0` | https://crates.io/crates/iana-time-zone/0.1.65 |
| `iana-time-zone-haiku` | 0.1.2 | `MIT OR Apache-2.0` | https://crates.io/crates/iana-time-zone-haiku/0.1.2 |
| `ico` | 0.6.0 | `MIT` | https://crates.io/crates/ico/0.6.0 |
| `icu_collections` | 2.4.0 | `Unicode-3.0` | https://crates.io/crates/icu_collections/2.4.0 |
| `icu_locale_core` | 2.4.0 | `Unicode-3.0` | https://crates.io/crates/icu_locale_core/2.4.0 |
| `icu_normalizer` | 2.4.0 | `Unicode-3.0` | https://crates.io/crates/icu_normalizer/2.4.0 |
| `icu_normalizer_data` | 2.4.0 | `Unicode-3.0` | https://crates.io/crates/icu_normalizer_data/2.4.0 |
| `icu_properties` | 2.4.0 | `Unicode-3.0` | https://crates.io/crates/icu_properties/2.4.0 |
| `icu_properties_data` | 2.4.0 | `Unicode-3.0` | https://crates.io/crates/icu_properties_data/2.4.0 |
| `icu_provider` | 2.4.0 | `Unicode-3.0` | https://crates.io/crates/icu_provider/2.4.0 |
| `ident_case` | 1.0.1 | `MIT/Apache-2.0` | https://crates.io/crates/ident_case/1.0.1 |
| `idna` | 1.1.0 | `MIT OR Apache-2.0` | https://crates.io/crates/idna/1.1.0 |
| `idna_adapter` | 1.2.2 | `Apache-2.0 OR MIT` | https://crates.io/crates/idna_adapter/1.2.2 |
| `image` | 0.25.10 | `MIT OR Apache-2.0` | https://crates.io/crates/image/0.25.10 |
| `image-webp` | 0.2.4 | `MIT OR Apache-2.0` | https://crates.io/crates/image-webp/0.2.4 |
| `indexmap` | 1.9.3 | `Apache-2.0 OR MIT` | https://crates.io/crates/indexmap/1.9.3 |
| `indexmap` | 2.14.2 | `Apache-2.0 OR MIT` | https://crates.io/crates/indexmap/2.14.2 |
| `infer` | 0.22.0 | `MIT` | https://crates.io/crates/infer/0.22.0 |
| `inotify` | 0.11.5 | `ISC` | https://crates.io/crates/inotify/0.11.5 |
| `inotify-sys` | 0.1.8 | `ISC` | https://crates.io/crates/inotify-sys/0.1.8 |
| `ipnet` | 2.12.2 | `MIT OR Apache-2.0` | https://crates.io/crates/ipnet/2.12.2 |
| `is-docker` | 0.2.0 | `MIT` | https://crates.io/crates/is-docker/0.2.0 |
| `is-wsl` | 0.4.0 | `MIT` | https://crates.io/crates/is-wsl/0.4.0 |
| `itoa` | 1.0.18 | `MIT OR Apache-2.0` | https://crates.io/crates/itoa/1.0.18 |
| `javascriptcore-rs` | 1.1.2 | `MIT` | https://crates.io/crates/javascriptcore-rs/1.1.2 |
| `javascriptcore-rs-sys` | 1.1.1 | `MIT` | https://crates.io/crates/javascriptcore-rs-sys/1.1.1 |
| `jiff` | 0.2.39 | `Unlicense OR MIT` | https://crates.io/crates/jiff/0.2.39 |
| `jiff-core` | 0.1.2 | `Unlicense OR MIT` | https://crates.io/crates/jiff-core/0.1.2 |
| `jiff-static` | 0.2.39 | `Unlicense OR MIT` | https://crates.io/crates/jiff-static/0.2.39 |
| `jiff-tzdb` | 0.1.9 | `Unlicense OR MIT` | https://crates.io/crates/jiff-tzdb/0.1.9 |
| `jiff-tzdb-platform` | 0.1.3 | `Unlicense OR MIT` | https://crates.io/crates/jiff-tzdb-platform/0.1.3 |
| `jni` | 0.21.1 | `MIT/Apache-2.0` | https://crates.io/crates/jni/0.21.1 |
| `jni` | 0.22.4 | `MIT OR Apache-2.0` | https://crates.io/crates/jni/0.22.4 |
| `jni-macros` | 0.22.4 | `MIT OR Apache-2.0` | https://crates.io/crates/jni-macros/0.22.4 |
| `jni-sys` | 0.3.1 | `MIT OR Apache-2.0` | https://crates.io/crates/jni-sys/0.3.1 |
| `jni-sys` | 0.4.1 | `MIT OR Apache-2.0` | https://crates.io/crates/jni-sys/0.4.1 |
| `jni-sys-macros` | 0.4.1 | `MIT OR Apache-2.0` | https://crates.io/crates/jni-sys-macros/0.4.1 |
| `js-sys` | 0.3.107 | `MIT OR Apache-2.0` | https://crates.io/crates/js-sys/0.3.107 |
| `json-patch` | 4.2.0 | `MIT/Apache-2.0` | https://crates.io/crates/json-patch/4.2.0 |
| `jsonptr` | 0.7.1 | `MIT OR Apache-2.0` | https://crates.io/crates/jsonptr/0.7.1 |
| `keyboard-types` | 0.8.3 | `MIT OR Apache-2.0` | https://crates.io/crates/keyboard-types/0.8.3 |
| `kqueue` | 1.2.1 | `MIT` | https://crates.io/crates/kqueue/1.2.1 |
| `kqueue-sys` | 1.1.2 | `MIT` | https://crates.io/crates/kqueue-sys/1.1.2 |
| `lazy_static` | 1.5.1 | `MIT OR Apache-2.0` | https://crates.io/crates/lazy_static/1.5.1 |
| `libappindicator` | 0.9.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/libappindicator/0.9.0 |
| `libappindicator-sys` | 0.9.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/libappindicator-sys/0.9.0 |
| `libc` | 0.2.191 | `MIT OR Apache-2.0` | https://crates.io/crates/libc/0.2.191 |
| `libdbus-sys` | 0.2.7 | `Apache-2.0/MIT` | https://crates.io/crates/libdbus-sys/0.2.7 |
| `libloading` | 0.7.4 | `ISC` | https://crates.io/crates/libloading/0.7.4 |
| `libredox` | 0.1.25 | `MIT` | https://crates.io/crates/libredox/0.1.25 |
| `libsqlite3-sys` | 0.40.0 | `MIT` | https://crates.io/crates/libsqlite3-sys/0.40.0 |
| `linux-raw-sys` | 0.12.1 | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://crates.io/crates/linux-raw-sys/0.12.1 |
| `litemap` | 0.8.3 | `Unicode-3.0` | https://crates.io/crates/litemap/0.8.3 |
| `lock_api` | 0.4.14 | `MIT OR Apache-2.0` | https://crates.io/crates/lock_api/0.4.14 |
| `lofty` | 0.22.4 | `MIT OR Apache-2.0` | https://crates.io/crates/lofty/0.22.4 |
| `lofty_attr` | 0.11.1 | `MIT OR Apache-2.0` | https://crates.io/crates/lofty_attr/0.11.1 |
| `log` | 0.4.35 | `MIT OR Apache-2.0` | https://crates.io/crates/log/0.4.35 |
| `lru-slab` | 0.1.3 | `MIT OR Apache-2.0 OR Zlib` | https://crates.io/crates/lru-slab/0.1.3 |
| `mach2` | 0.4.3 | `BSD-2-Clause OR MIT OR Apache-2.0` | https://crates.io/crates/mach2/0.4.3 |
| `markup5ever` | 0.39.0 | `MIT OR Apache-2.0` | https://crates.io/crates/markup5ever/0.39.0 |
| `md-5` | 0.10.6 | `MIT OR Apache-2.0` | https://crates.io/crates/md-5/0.10.6 |
| `memchr` | 2.8.3 | `Unlicense OR MIT` | https://crates.io/crates/memchr/2.8.3 |
| `memoffset` | 0.9.1 | `MIT` | https://crates.io/crates/memoffset/0.9.1 |
| `mime` | 0.3.18 | `MIT OR Apache-2.0` | https://crates.io/crates/mime/0.3.18 |
| `minisign-verify` | 0.3.0 | `MIT` | https://crates.io/crates/minisign-verify/0.3.0 |
| `miniz_oxide` | 0.8.9 | `MIT OR Zlib OR Apache-2.0` | https://crates.io/crates/miniz_oxide/0.8.9 |
| `miniz_oxide` | 0.9.1 | `MIT OR Zlib OR Apache-2.0` | https://crates.io/crates/miniz_oxide/0.9.1 |
| `mio` | 1.2.4 | `MIT` | https://crates.io/crates/mio/1.2.4 |
| `moxcms` | 0.8.1 | `BSD-3-Clause OR Apache-2.0` | https://crates.io/crates/moxcms/0.8.1 |
| `muda` | 0.20.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/muda/0.20.0 |
| `multiversion_no_op` | 1.0.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/multiversion_no_op/1.0.0 |
| `ndk` | 0.9.0 | `MIT OR Apache-2.0` | https://crates.io/crates/ndk/0.9.0 |
| `ndk-context` | 0.1.1 | `MIT OR Apache-2.0` | https://crates.io/crates/ndk-context/0.1.1 |
| `ndk-sys` | 0.6.0+11769913 | `MIT OR Apache-2.0` | https://crates.io/crates/ndk-sys/0.6.0+11769913 |
| `new_debug_unreachable` | 1.0.6 | `MIT` | https://crates.io/crates/new_debug_unreachable/1.0.6 |
| `nix` | 0.32.0 | `MIT` | https://crates.io/crates/nix/0.32.0 |
| `notify` | 8.2.1 | `CC0-1.0` | https://crates.io/crates/notify/8.2.1 |
| `notify-types` | 2.2.0 | `MIT OR Apache-2.0` | https://crates.io/crates/notify-types/2.2.0 |
| `num-bigint` | 0.4.8 | `MIT OR Apache-2.0` | https://crates.io/crates/num-bigint/0.4.8 |
| `num-conv` | 0.2.2 | `MIT OR Apache-2.0` | https://crates.io/crates/num-conv/0.2.2 |
| `num-derive` | 0.4.2 | `MIT OR Apache-2.0` | https://crates.io/crates/num-derive/0.4.2 |
| `num-integer` | 0.1.47 | `MIT OR Apache-2.0` | https://crates.io/crates/num-integer/0.1.47 |
| `num-rational` | 0.4.2 | `MIT OR Apache-2.0` | https://crates.io/crates/num-rational/0.4.2 |
| `num-traits` | 0.2.19 | `MIT OR Apache-2.0` | https://crates.io/crates/num-traits/0.2.19 |
| `num_cpus` | 1.17.0 | `MIT OR Apache-2.0` | https://crates.io/crates/num_cpus/1.17.0 |
| `num_enum` | 0.7.6 | `BSD-3-Clause OR MIT OR Apache-2.0` | https://crates.io/crates/num_enum/0.7.6 |
| `num_enum_derive` | 0.7.6 | `BSD-3-Clause OR MIT OR Apache-2.0` | https://crates.io/crates/num_enum_derive/0.7.6 |
| `objc2` | 0.6.5 | `MIT` | https://crates.io/crates/objc2/0.6.5 |
| `objc2-app-kit` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-app-kit/0.3.2 |
| `objc2-audio-toolbox` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-audio-toolbox/0.3.2 |
| `objc2-cloud-kit` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-cloud-kit/0.3.2 |
| `objc2-core-audio` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-core-audio/0.3.2 |
| `objc2-core-audio-types` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-core-audio-types/0.3.2 |
| `objc2-core-data` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-core-data/0.3.2 |
| `objc2-core-foundation` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-core-foundation/0.3.2 |
| `objc2-core-graphics` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-core-graphics/0.3.2 |
| `objc2-core-image` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-core-image/0.3.2 |
| `objc2-core-location` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-core-location/0.3.2 |
| `objc2-core-services` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-core-services/0.3.2 |
| `objc2-core-text` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-core-text/0.3.2 |
| `objc2-encode` | 4.1.0 | `MIT` | https://crates.io/crates/objc2-encode/4.1.0 |
| `objc2-exception-helper` | 0.1.1 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-exception-helper/0.1.1 |
| `objc2-foundation` | 0.3.2 | `MIT` | https://crates.io/crates/objc2-foundation/0.3.2 |
| `objc2-io-surface` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-io-surface/0.3.2 |
| `objc2-osa-kit` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-osa-kit/0.3.2 |
| `objc2-quartz-core` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-quartz-core/0.3.2 |
| `objc2-ui-kit` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-ui-kit/0.3.2 |
| `objc2-user-notifications` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-user-notifications/0.3.2 |
| `objc2-web-kit` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/objc2-web-kit/0.3.2 |
| `ogg_pager` | 0.7.2 | `MIT OR Apache-2.0` | https://crates.io/crates/ogg_pager/0.7.2 |
| `once_cell` | 1.21.4 | `MIT OR Apache-2.0` | https://crates.io/crates/once_cell/1.21.4 |
| `open` | 5.4.5 | `MIT` | https://crates.io/crates/open/5.4.5 |
| `openssl-probe` | 0.2.2 | `MIT OR Apache-2.0` | https://crates.io/crates/openssl-probe/0.2.2 |
| `option-ext` | 0.2.0 | `MPL-2.0` | https://crates.io/crates/option-ext/0.2.0 |
| `opus-pure` | 0.2.3 | `BSD-3-Clause` | https://crates.io/crates/opus-pure/0.2.3 |
| `ordered-stream` | 0.2.0 | `MIT OR Apache-2.0` | https://crates.io/crates/ordered-stream/0.2.0 |
| `osakit` | 0.3.1 | `MIT OR Apache-2.0` | https://crates.io/crates/osakit/0.3.1 |
| `pango` | 0.18.3 | `MIT` | https://crates.io/crates/pango/0.18.3 |
| `pango-sys` | 0.18.0 | `MIT` | https://crates.io/crates/pango-sys/0.18.0 |
| `parking` | 2.2.1 | `Apache-2.0 OR MIT` | https://crates.io/crates/parking/2.2.1 |
| `parking_lot` | 0.12.5 | `MIT OR Apache-2.0` | https://crates.io/crates/parking_lot/0.12.5 |
| `parking_lot_core` | 0.9.12 | `MIT OR Apache-2.0` | https://crates.io/crates/parking_lot_core/0.9.12 |
| `paste` | 1.0.15 | `MIT OR Apache-2.0` | https://crates.io/crates/paste/1.0.15 |
| `percent-encoding` | 2.3.2 | `MIT OR Apache-2.0` | https://crates.io/crates/percent-encoding/2.3.2 |
| `phf` | 0.13.1 | `MIT` | https://crates.io/crates/phf/0.13.1 |
| `phf_codegen` | 0.13.1 | `MIT` | https://crates.io/crates/phf_codegen/0.13.1 |
| `phf_generator` | 0.13.1 | `MIT` | https://crates.io/crates/phf_generator/0.13.1 |
| `phf_macros` | 0.13.1 | `MIT` | https://crates.io/crates/phf_macros/0.13.1 |
| `phf_shared` | 0.13.1 | `MIT` | https://crates.io/crates/phf_shared/0.13.1 |
| `pin-project-lite` | 0.2.17 | `Apache-2.0 OR MIT` | https://crates.io/crates/pin-project-lite/0.2.17 |
| `piper` | 0.2.5 | `MIT OR Apache-2.0` | https://crates.io/crates/piper/0.2.5 |
| `pkg-config` | 0.3.34 | `MIT OR Apache-2.0` | https://crates.io/crates/pkg-config/0.3.34 |
| `plist` | 1.10.3 | `MIT` | https://crates.io/crates/plist/1.10.3 |
| `png` | 0.18.1 | `MIT OR Apache-2.0` | https://crates.io/crates/png/0.18.1 |
| `polling` | 3.11.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/polling/3.11.0 |
| `portable-atomic` | 1.15.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/portable-atomic/1.15.0 |
| `portable-atomic-util` | 0.2.8 | `Apache-2.0 OR MIT` | https://crates.io/crates/portable-atomic-util/0.2.8 |
| `potential_utf` | 0.1.6 | `Unicode-3.0` | https://crates.io/crates/potential_utf/0.1.6 |
| `powerfmt` | 0.2.1 | `MIT OR Apache-2.0` | https://crates.io/crates/powerfmt/0.2.1 |
| `ppv-lite86` | 0.2.21 | `MIT OR Apache-2.0` | https://crates.io/crates/ppv-lite86/0.2.21 |
| `precomputed-hash` | 0.1.1 | `MIT` | https://crates.io/crates/precomputed-hash/0.1.1 |
| `proc-macro-crate` | 1.3.1 | `MIT OR Apache-2.0` | https://crates.io/crates/proc-macro-crate/1.3.1 |
| `proc-macro-crate` | 2.0.2 | `MIT OR Apache-2.0` | https://crates.io/crates/proc-macro-crate/2.0.2 |
| `proc-macro-crate` | 3.5.0 | `MIT OR Apache-2.0` | https://crates.io/crates/proc-macro-crate/3.5.0 |
| `proc-macro-error` | 1.0.4 | `MIT OR Apache-2.0` | https://crates.io/crates/proc-macro-error/1.0.4 |
| `proc-macro-error-attr` | 1.0.4 | `MIT OR Apache-2.0` | https://crates.io/crates/proc-macro-error-attr/1.0.4 |
| `proc-macro2` | 1.0.107 | `MIT OR Apache-2.0` | https://crates.io/crates/proc-macro2/1.0.107 |
| `pxfm` | 0.1.30 | `BSD-3-Clause OR Apache-2.0` | https://crates.io/crates/pxfm/0.1.30 |
| `quick-error` | 2.0.1 | `MIT/Apache-2.0` | https://crates.io/crates/quick-error/2.0.1 |
| `quick-xml` | 0.37.5 | `MIT` | https://crates.io/crates/quick-xml/0.37.5 |
| `quick-xml` | 0.42.0 | `MIT` | https://crates.io/crates/quick-xml/0.42.0 |
| `quinn` | 0.11.12 | `MIT OR Apache-2.0` | https://crates.io/crates/quinn/0.11.12 |
| `quinn-proto` | 0.11.19 | `MIT OR Apache-2.0` | https://crates.io/crates/quinn-proto/0.11.19 |
| `quinn-udp` | 0.5.16 | `MIT OR Apache-2.0` | https://crates.io/crates/quinn-udp/0.5.16 |
| `quote` | 1.0.47 | `MIT OR Apache-2.0` | https://crates.io/crates/quote/1.0.47 |
| `r-efi` | 5.3.0 | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | https://crates.io/crates/r-efi/5.3.0 |
| `r-efi` | 6.0.0 | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | https://crates.io/crates/r-efi/6.0.0 |
| `rand` | 0.10.3 | `MIT OR Apache-2.0` | https://crates.io/crates/rand/0.10.3 |
| `rand` | 0.9.5 | `MIT OR Apache-2.0` | https://crates.io/crates/rand/0.9.5 |
| `rand_chacha` | 0.9.0 | `MIT OR Apache-2.0` | https://crates.io/crates/rand_chacha/0.9.0 |
| `rand_core` | 0.10.1 | `MIT OR Apache-2.0` | https://crates.io/crates/rand_core/0.10.1 |
| `rand_core` | 0.9.5 | `MIT OR Apache-2.0` | https://crates.io/crates/rand_core/0.9.5 |
| `rand_pcg` | 0.10.2 | `MIT OR Apache-2.0` | https://crates.io/crates/rand_pcg/0.10.2 |
| `raw-window-handle` | 0.6.2 | `MIT OR Apache-2.0 OR Zlib` | https://crates.io/crates/raw-window-handle/0.6.2 |
| `redox_syscall` | 0.5.18 | `MIT` | https://crates.io/crates/redox_syscall/0.5.18 |
| `redox_users` | 0.5.3 | `MIT` | https://crates.io/crates/redox_users/0.5.3 |
| `ref-cast` | 1.0.27 | `MIT OR Apache-2.0` | https://crates.io/crates/ref-cast/1.0.27 |
| `ref-cast-impl` | 1.0.27 | `MIT OR Apache-2.0` | https://crates.io/crates/ref-cast-impl/1.0.27 |
| `regex` | 1.13.1 | `MIT OR Apache-2.0` | https://crates.io/crates/regex/1.13.1 |
| `regex-automata` | 0.4.18 | `MIT OR Apache-2.0` | https://crates.io/crates/regex-automata/0.4.18 |
| `regex-syntax` | 0.8.11 | `MIT OR Apache-2.0` | https://crates.io/crates/regex-syntax/0.8.11 |
| `reqwest` | 0.12.28 | `MIT OR Apache-2.0` | https://crates.io/crates/reqwest/0.12.28 |
| `reqwest` | 0.13.5 | `MIT OR Apache-2.0` | https://crates.io/crates/reqwest/0.13.5 |
| `rfd` | 0.17.2 | `MIT` | https://crates.io/crates/rfd/0.17.2 |
| `ring` | 0.17.14 | `Apache-2.0 AND ISC` | https://crates.io/crates/ring/0.17.14 |
| `rodio` | 0.21.1 | `MIT OR Apache-2.0` | https://crates.io/crates/rodio/0.21.1 |
| `rsqlite-vfs` | 0.2.0 | `MIT` | https://crates.io/crates/rsqlite-vfs/0.2.0 |
| `rusqlite` | 0.42.0 | `MIT` | https://crates.io/crates/rusqlite/0.42.0 |
| `rustc-hash` | 2.1.3 | `Apache-2.0 OR MIT` | https://crates.io/crates/rustc-hash/2.1.3 |
| `rustc_version` | 0.4.1 | `MIT OR Apache-2.0` | https://crates.io/crates/rustc_version/0.4.1 |
| `rustix` | 1.1.6 | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://crates.io/crates/rustix/1.1.6 |
| `rustls` | 0.23.46 | `Apache-2.0 OR ISC OR MIT` | https://crates.io/crates/rustls/0.23.46 |
| `rustls-native-certs` | 0.8.5 | `Apache-2.0 OR ISC OR MIT` | https://crates.io/crates/rustls-native-certs/0.8.5 |
| `rustls-pki-types` | 1.15.1 | `MIT OR Apache-2.0` | https://crates.io/crates/rustls-pki-types/1.15.1 |
| `rustls-platform-verifier` | 0.7.1 | `MIT OR Apache-2.0` | https://crates.io/crates/rustls-platform-verifier/0.7.1 |
| `rustls-platform-verifier-android` | 0.2.0 | `MIT OR Apache-2.0` | https://crates.io/crates/rustls-platform-verifier-android/0.2.0 |
| `rustls-webpki` | 0.103.16 | `ISC` | https://crates.io/crates/rustls-webpki/0.103.16 |
| `rustversion` | 1.0.23 | `MIT OR Apache-2.0` | https://crates.io/crates/rustversion/1.0.23 |
| `ryu` | 1.0.23 | `Apache-2.0 OR BSL-1.0` | https://crates.io/crates/ryu/1.0.23 |
| `same-file` | 1.0.6 | `Unlicense/MIT` | https://crates.io/crates/same-file/1.0.6 |
| `schannel` | 0.1.30 | `MIT` | https://crates.io/crates/schannel/0.1.30 |
| `schemars` | 0.8.22 | `MIT` | https://crates.io/crates/schemars/0.8.22 |
| `schemars` | 0.9.0 | `MIT` | https://crates.io/crates/schemars/0.9.0 |
| `schemars` | 1.2.3 | `MIT` | https://crates.io/crates/schemars/1.2.3 |
| `schemars_derive` | 0.8.22 | `MIT` | https://crates.io/crates/schemars_derive/0.8.22 |
| `scopeguard` | 1.2.0 | `MIT OR Apache-2.0` | https://crates.io/crates/scopeguard/1.2.0 |
| `security-framework` | 3.7.0 | `MIT OR Apache-2.0` | https://crates.io/crates/security-framework/3.7.0 |
| `security-framework-sys` | 2.17.0 | `MIT OR Apache-2.0` | https://crates.io/crates/security-framework-sys/2.17.0 |
| `selectors` | 0.38.0 | `MPL-2.0` | https://crates.io/crates/selectors/0.38.0 |
| `semver` | 1.0.28 | `MIT OR Apache-2.0` | https://crates.io/crates/semver/1.0.28 |
| `serde` | 1.0.229 | `MIT OR Apache-2.0` | https://crates.io/crates/serde/1.0.229 |
| `serde-untagged` | 0.1.9 | `MIT OR Apache-2.0` | https://crates.io/crates/serde-untagged/0.1.9 |
| `serde_core` | 1.0.229 | `MIT OR Apache-2.0` | https://crates.io/crates/serde_core/1.0.229 |
| `serde_derive` | 1.0.229 | `MIT OR Apache-2.0` | https://crates.io/crates/serde_derive/1.0.229 |
| `serde_derive_internals` | 0.29.1 | `MIT OR Apache-2.0` | https://crates.io/crates/serde_derive_internals/0.29.1 |
| `serde_json` | 1.0.154 | `MIT OR Apache-2.0` | https://crates.io/crates/serde_json/1.0.154 |
| `serde_repr` | 0.1.21 | `MIT OR Apache-2.0` | https://crates.io/crates/serde_repr/0.1.21 |
| `serde_spanned` | 0.6.9 | `MIT OR Apache-2.0` | https://crates.io/crates/serde_spanned/0.6.9 |
| `serde_spanned` | 1.1.2 | `MIT OR Apache-2.0` | https://crates.io/crates/serde_spanned/1.1.2 |
| `serde_urlencoded` | 0.7.1 | `MIT/Apache-2.0` | https://crates.io/crates/serde_urlencoded/0.7.1 |
| `serde_with` | 3.24.0 | `MIT OR Apache-2.0` | https://crates.io/crates/serde_with/3.24.0 |
| `serde_with_macros` | 3.24.0 | `MIT OR Apache-2.0` | https://crates.io/crates/serde_with_macros/3.24.0 |
| `serialize-to-javascript` | 0.1.2 | `MIT OR Apache-2.0` | https://crates.io/crates/serialize-to-javascript/0.1.2 |
| `serialize-to-javascript-impl` | 0.1.2 | `MIT OR Apache-2.0` | https://crates.io/crates/serialize-to-javascript-impl/0.1.2 |
| `servo_arc` | 0.4.3 | `MIT OR Apache-2.0` | https://crates.io/crates/servo_arc/0.4.3 |
| `sha1` | 0.10.7 | `MIT OR Apache-2.0` | https://crates.io/crates/sha1/0.10.7 |
| `sha2` | 0.10.9 | `MIT OR Apache-2.0` | https://crates.io/crates/sha2/0.10.9 |
| `sha2` | 0.11.1 | `MIT OR Apache-2.0` | https://crates.io/crates/sha2/0.11.1 |
| `shlex` | 2.0.1 | `MIT OR Apache-2.0` | https://crates.io/crates/shlex/2.0.1 |
| `signal-hook-registry` | 1.4.8 | `MIT OR Apache-2.0` | https://crates.io/crates/signal-hook-registry/1.4.8 |
| `simd-adler32` | 0.3.10 | `MIT` | https://crates.io/crates/simd-adler32/0.3.10 |
| `simd_cesu8` | 1.2.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/simd_cesu8/1.2.0 |
| `simdutf8` | 0.1.5 | `MIT OR Apache-2.0` | https://crates.io/crates/simdutf8/0.1.5 |
| `siphasher` | 1.0.4 | `MIT OR Apache-2.0` | https://crates.io/crates/siphasher/1.0.4 |
| `slab` | 0.4.12 | `MIT` | https://crates.io/crates/slab/0.4.12 |
| `smallvec` | 1.16.4 | `MIT OR Apache-2.0` | https://crates.io/crates/smallvec/1.16.4 |
| `socket2` | 0.6.5 | `MIT OR Apache-2.0` | https://crates.io/crates/socket2/0.6.5 |
| `softbuffer` | 0.4.8 | `MIT OR Apache-2.0` | https://crates.io/crates/softbuffer/0.4.8 |
| `soup3` | 0.5.0 | `MIT` | https://crates.io/crates/soup3/0.5.0 |
| `soup3-sys` | 0.5.0 | `MIT` | https://crates.io/crates/soup3-sys/0.5.0 |
| `sqlite-wasm-rs` | 0.6.3 | `MIT` | https://crates.io/crates/sqlite-wasm-rs/0.6.3 |
| `stable_deref_trait` | 1.2.1 | `MIT OR Apache-2.0` | https://crates.io/crates/stable_deref_trait/1.2.1 |
| `static_vcruntime` | 3.0.0 | `MIT OR Apache-2.0 OR Zlib` | https://crates.io/crates/static_vcruntime/3.0.0 |
| `string_cache` | 0.9.0 | `MIT OR Apache-2.0` | https://crates.io/crates/string_cache/0.9.0 |
| `string_cache_codegen` | 0.6.1 | `MIT OR Apache-2.0` | https://crates.io/crates/string_cache_codegen/0.6.1 |
| `strsim` | 0.11.1 | `MIT` | https://crates.io/crates/strsim/0.11.1 |
| `subtle` | 2.6.1 | `BSD-3-Clause` | https://crates.io/crates/subtle/2.6.1 |
| `swift-rs` | 1.0.9 | `MIT OR Apache-2.0` | https://crates.io/crates/swift-rs/1.0.9 |
| `symphonia` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia/0.5.5 |
| `symphonia-bundle-flac` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-bundle-flac/0.5.5 |
| `symphonia-bundle-mp3` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-bundle-mp3/0.5.5 |
| `symphonia-codec-aac` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-codec-aac/0.5.5 |
| `symphonia-codec-adpcm` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-codec-adpcm/0.5.5 |
| `symphonia-codec-alac` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-codec-alac/0.5.5 |
| `symphonia-codec-pcm` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-codec-pcm/0.5.5 |
| `symphonia-codec-vorbis` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-codec-vorbis/0.5.5 |
| `symphonia-core` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-core/0.5.5 |
| `symphonia-format-caf` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-format-caf/0.5.5 |
| `symphonia-format-isomp4` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-format-isomp4/0.5.5 |
| `symphonia-format-mkv` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-format-mkv/0.5.5 |
| `symphonia-format-ogg` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-format-ogg/0.5.5 |
| `symphonia-format-riff` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-format-riff/0.5.5 |
| `symphonia-metadata` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-metadata/0.5.5 |
| `symphonia-utils-xiph` | 0.5.5 | `MPL-2.0` | https://crates.io/crates/symphonia-utils-xiph/0.5.5 |
| `syn` | 1.0.109 | `MIT OR Apache-2.0` | https://crates.io/crates/syn/1.0.109 |
| `syn` | 2.0.119 | `MIT OR Apache-2.0` | https://crates.io/crates/syn/2.0.119 |
| `syn` | 3.0.9 | `MIT OR Apache-2.0` | https://crates.io/crates/syn/3.0.9 |
| `sync_wrapper` | 1.0.2 | `Apache-2.0` | https://crates.io/crates/sync_wrapper/1.0.2 |
| `synstructure` | 0.14.0 | `MIT` | https://crates.io/crates/synstructure/0.14.0 |
| `system-configuration` | 0.7.0 | `MIT OR Apache-2.0` | https://crates.io/crates/system-configuration/0.7.0 |
| `system-configuration-sys` | 0.6.0 | `MIT OR Apache-2.0` | https://crates.io/crates/system-configuration-sys/0.6.0 |
| `system-deps` | 6.2.2 | `MIT OR Apache-2.0` | https://crates.io/crates/system-deps/6.2.2 |
| `tao` | 0.37.2 | `Apache-2.0` | https://crates.io/crates/tao/0.37.2 |
| `tao-macros` | 0.1.4 | `MIT OR Apache-2.0` | https://crates.io/crates/tao-macros/0.1.4 |
| `tar` | 0.4.46 | `MIT OR Apache-2.0` | https://crates.io/crates/tar/0.4.46 |
| `target-lexicon` | 0.12.16 | `Apache-2.0 WITH LLVM-exception` | https://crates.io/crates/target-lexicon/0.12.16 |
| `tauri` | 2.12.5 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri/2.12.5 |
| `tauri-build` | 2.7.4 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-build/2.7.4 |
| `tauri-codegen` | 2.7.4 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-codegen/2.7.4 |
| `tauri-macros` | 2.7.4 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-macros/2.7.4 |
| `tauri-plugin` | 2.7.2 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-plugin/2.7.2 |
| `tauri-plugin-dialog` | 2.8.4 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-plugin-dialog/2.8.4 |
| `tauri-plugin-fs` | 2.7.1 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-plugin-fs/2.7.1 |
| `tauri-plugin-opener` | 2.7.2 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-plugin-opener/2.7.2 |
| `tauri-plugin-updater` | 2.14.1 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-plugin-updater/2.14.1 |
| `tauri-plugin-window-state` | 2.5.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-plugin-window-state/2.5.0 |
| `tauri-runtime` | 2.12.2 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-runtime/2.12.2 |
| `tauri-runtime-wry` | 2.12.3 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-runtime-wry/2.12.3 |
| `tauri-utils` | 2.10.2 | `Apache-2.0 OR MIT` | https://crates.io/crates/tauri-utils/2.10.2 |
| `tauri-winres` | 0.3.7 | `MIT` | https://crates.io/crates/tauri-winres/0.3.7 |
| `tempfile` | 3.27.0 | `MIT OR Apache-2.0` | https://crates.io/crates/tempfile/3.27.0 |
| `tendril` | 0.5.1 | `MIT OR Apache-2.0` | https://crates.io/crates/tendril/0.5.1 |
| `thiserror` | 1.0.69 | `MIT OR Apache-2.0` | https://crates.io/crates/thiserror/1.0.69 |
| `thiserror` | 2.0.21 | `MIT OR Apache-2.0` | https://crates.io/crates/thiserror/2.0.21 |
| `thiserror-impl` | 1.0.69 | `MIT OR Apache-2.0` | https://crates.io/crates/thiserror-impl/1.0.69 |
| `thiserror-impl` | 2.0.21 | `MIT OR Apache-2.0` | https://crates.io/crates/thiserror-impl/2.0.21 |
| `time` | 0.3.55 | `MIT OR Apache-2.0` | https://crates.io/crates/time/0.3.55 |
| `time-core` | 0.1.9 | `MIT OR Apache-2.0` | https://crates.io/crates/time-core/0.1.9 |
| `time-macros` | 0.2.32 | `MIT OR Apache-2.0` | https://crates.io/crates/time-macros/0.2.32 |
| `tinystr` | 0.8.5 | `Unicode-3.0` | https://crates.io/crates/tinystr/0.8.5 |
| `tinyvec` | 1.13.3 | `Zlib OR Apache-2.0 OR MIT` | https://crates.io/crates/tinyvec/1.13.3 |
| `tokio` | 1.54.1 | `MIT` | https://crates.io/crates/tokio/1.54.1 |
| `tokio-macros` | 2.7.2 | `MIT` | https://crates.io/crates/tokio-macros/2.7.2 |
| `tokio-rustls` | 0.26.6 | `MIT OR Apache-2.0` | https://crates.io/crates/tokio-rustls/0.26.6 |
| `tokio-util` | 0.7.20 | `MIT` | https://crates.io/crates/tokio-util/0.7.20 |
| `toml` | 0.8.2 | `MIT OR Apache-2.0` | https://crates.io/crates/toml/0.8.2 |
| `toml` | 1.2.0+spec-1.1.0 | `MIT OR Apache-2.0` | https://crates.io/crates/toml/1.2.0+spec-1.1.0 |
| `toml_datetime` | 0.6.3 | `MIT OR Apache-2.0` | https://crates.io/crates/toml_datetime/0.6.3 |
| `toml_datetime` | 1.1.2+spec-1.1.0 | `MIT OR Apache-2.0` | https://crates.io/crates/toml_datetime/1.1.2+spec-1.1.0 |
| `toml_edit` | 0.19.15 | `MIT OR Apache-2.0` | https://crates.io/crates/toml_edit/0.19.15 |
| `toml_edit` | 0.20.2 | `MIT OR Apache-2.0` | https://crates.io/crates/toml_edit/0.20.2 |
| `toml_edit` | 0.25.18+spec-1.1.0 | `MIT OR Apache-2.0` | https://crates.io/crates/toml_edit/0.25.18+spec-1.1.0 |
| `toml_parser` | 1.1.5+spec-1.1.0 | `MIT OR Apache-2.0` | https://crates.io/crates/toml_parser/1.1.5+spec-1.1.0 |
| `toml_writer` | 1.2.0+spec-1.1.0 | `MIT OR Apache-2.0` | https://crates.io/crates/toml_writer/1.2.0+spec-1.1.0 |
| `tower` | 0.5.3 | `MIT` | https://crates.io/crates/tower/0.5.3 |
| `tower-http` | 0.6.11 | `MIT` | https://crates.io/crates/tower-http/0.6.11 |
| `tower-layer` | 0.3.3 | `MIT` | https://crates.io/crates/tower-layer/0.3.3 |
| `tower-service` | 0.3.3 | `MIT` | https://crates.io/crates/tower-service/0.3.3 |
| `tracing` | 0.1.44 | `MIT` | https://crates.io/crates/tracing/0.1.44 |
| `tracing-attributes` | 0.1.31 | `MIT` | https://crates.io/crates/tracing-attributes/0.1.31 |
| `tracing-core` | 0.1.36 | `MIT` | https://crates.io/crates/tracing-core/0.1.36 |
| `tray-icon` | 0.25.1 | `MIT OR Apache-2.0` | https://crates.io/crates/tray-icon/0.25.1 |
| `try-lock` | 0.2.5 | `MIT` | https://crates.io/crates/try-lock/0.2.5 |
| `typed-path` | 0.13.0 | `MIT OR Apache-2.0` | https://crates.io/crates/typed-path/0.13.0 |
| `typeid` | 1.0.3 | `MIT OR Apache-2.0` | https://crates.io/crates/typeid/1.0.3 |
| `typenum` | 1.20.1 | `MIT OR Apache-2.0` | https://crates.io/crates/typenum/1.20.1 |
| `uds_windows` | 1.2.1 | `MIT` | https://crates.io/crates/uds_windows/1.2.1 |
| `unicode-ident` | 1.0.27 | `(MIT OR Apache-2.0) AND Unicode-3.0` | https://crates.io/crates/unicode-ident/1.0.27 |
| `unicode-normalization` | 0.1.26 | `(MIT OR Apache-2.0) AND Unicode-3.0` | https://crates.io/crates/unicode-normalization/0.1.26 |
| `unicode-segmentation` | 1.13.3 | `MIT OR Apache-2.0` | https://crates.io/crates/unicode-segmentation/1.13.3 |
| `untrusted` | 0.9.0 | `ISC` | https://crates.io/crates/untrusted/0.9.0 |
| `url` | 2.5.8 | `MIT OR Apache-2.0` | https://crates.io/crates/url/2.5.8 |
| `urlpattern` | 0.6.0 | `MIT` | https://crates.io/crates/urlpattern/0.6.0 |
| `utf8_iter` | 1.1.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/utf8_iter/1.1.0 |
| `utf_types` | 1.0.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/utf_types/1.0.0 |
| `uuid` | 1.29.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/uuid/1.29.0 |
| `vcpkg` | 0.2.15 | `MIT/Apache-2.0` | https://crates.io/crates/vcpkg/0.2.15 |
| `version-compare` | 0.2.1 | `MIT` | https://crates.io/crates/version-compare/0.2.1 |
| `version_check` | 0.9.5 | `MIT/Apache-2.0` | https://crates.io/crates/version_check/0.9.5 |
| `vswhom` | 0.1.0 | `MIT` | https://crates.io/crates/vswhom/0.1.0 |
| `vswhom-sys` | 0.1.3 | `MIT` | https://crates.io/crates/vswhom-sys/0.1.3 |
| `walkdir` | 2.5.0 | `Unlicense/MIT` | https://crates.io/crates/walkdir/2.5.0 |
| `want` | 0.3.2 | `MIT` | https://crates.io/crates/want/0.3.2 |
| `wasi` | 0.11.1+wasi-snapshot-preview1 | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://crates.io/crates/wasi/0.11.1+wasi-snapshot-preview1 |
| `wasip2` | 1.0.4+wasi-0.2.12 | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://crates.io/crates/wasip2/1.0.4+wasi-0.2.12 |
| `wasm-bindgen` | 0.2.130 | `MIT OR Apache-2.0` | https://crates.io/crates/wasm-bindgen/0.2.130 |
| `wasm-bindgen-futures` | 0.4.80 | `MIT OR Apache-2.0` | https://crates.io/crates/wasm-bindgen-futures/0.4.80 |
| `wasm-bindgen-macro` | 0.2.130 | `MIT OR Apache-2.0` | https://crates.io/crates/wasm-bindgen-macro/0.2.130 |
| `wasm-bindgen-macro-support` | 0.2.130 | `MIT OR Apache-2.0` | https://crates.io/crates/wasm-bindgen-macro-support/0.2.130 |
| `wasm-bindgen-shared` | 0.2.130 | `MIT OR Apache-2.0` | https://crates.io/crates/wasm-bindgen-shared/0.2.130 |
| `wasm-streams` | 0.5.0 | `MIT OR Apache-2.0` | https://crates.io/crates/wasm-streams/0.5.0 |
| `web-sys` | 0.3.107 | `MIT OR Apache-2.0` | https://crates.io/crates/web-sys/0.3.107 |
| `web-time` | 1.1.0 | `MIT OR Apache-2.0` | https://crates.io/crates/web-time/1.1.0 |
| `web_atoms` | 0.2.6 | `MIT OR Apache-2.0` | https://crates.io/crates/web_atoms/0.2.6 |
| `webkit2gtk` | 2.0.2 | `MIT` | https://crates.io/crates/webkit2gtk/2.0.2 |
| `webkit2gtk-sys` | 2.0.2 | `MIT` | https://crates.io/crates/webkit2gtk-sys/2.0.2 |
| `webpki-root-certs` | 1.0.12 | `CDLA-Permissive-2.0` | https://crates.io/crates/webpki-root-certs/1.0.12 |
| `webpki-roots` | 1.0.11 | `CDLA-Permissive-2.0` | https://crates.io/crates/webpki-roots/1.0.11 |
| `webview2-com` | 0.39.1 | `MIT` | https://crates.io/crates/webview2-com/0.39.1 |
| `webview2-com-macros` | 0.8.1 | `MIT` | https://crates.io/crates/webview2-com-macros/0.8.1 |
| `webview2-com-sys` | 0.39.1 | `MIT` | https://crates.io/crates/webview2-com-sys/0.39.1 |
| `winapi` | 0.3.9 | `MIT/Apache-2.0` | https://crates.io/crates/winapi/0.3.9 |
| `winapi-i686-pc-windows-gnu` | 0.4.0 | `MIT/Apache-2.0` | https://crates.io/crates/winapi-i686-pc-windows-gnu/0.4.0 |
| `winapi-util` | 0.1.11 | `Unlicense OR MIT` | https://crates.io/crates/winapi-util/0.1.11 |
| `winapi-x86_64-pc-windows-gnu` | 0.4.0 | `MIT/Apache-2.0` | https://crates.io/crates/winapi-x86_64-pc-windows-gnu/0.4.0 |
| `window-vibrancy` | 0.8.1 | `Apache-2.0 OR MIT` | https://crates.io/crates/window-vibrancy/0.8.1 |
| `windows` | 0.54.0 | `MIT OR Apache-2.0` | https://crates.io/crates/windows/0.54.0 |
| `windows` | 0.62.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows/0.62.2 |
| `windows-collections` | 0.3.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-collections/0.3.2 |
| `windows-core` | 0.54.0 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-core/0.54.0 |
| `windows-core` | 0.62.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-core/0.62.2 |
| `windows-future` | 0.3.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-future/0.3.2 |
| `windows-implement` | 0.60.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-implement/0.60.2 |
| `windows-interface` | 0.59.3 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-interface/0.59.3 |
| `windows-link` | 0.2.1 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-link/0.2.1 |
| `windows-numerics` | 0.3.1 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-numerics/0.3.1 |
| `windows-registry` | 0.6.1 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-registry/0.6.1 |
| `windows-result` | 0.1.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-result/0.1.2 |
| `windows-result` | 0.4.1 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-result/0.4.1 |
| `windows-strings` | 0.5.1 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-strings/0.5.1 |
| `windows-sys` | 0.45.0 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-sys/0.45.0 |
| `windows-sys` | 0.52.0 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-sys/0.52.0 |
| `windows-sys` | 0.61.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-sys/0.61.2 |
| `windows-targets` | 0.42.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-targets/0.42.2 |
| `windows-targets` | 0.52.6 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-targets/0.52.6 |
| `windows-threading` | 0.2.1 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-threading/0.2.1 |
| `windows-version` | 0.1.7 | `MIT OR Apache-2.0` | https://crates.io/crates/windows-version/0.1.7 |
| `windows_aarch64_gnullvm` | 0.42.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_aarch64_gnullvm/0.42.2 |
| `windows_aarch64_gnullvm` | 0.52.6 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_aarch64_gnullvm/0.52.6 |
| `windows_aarch64_msvc` | 0.42.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_aarch64_msvc/0.42.2 |
| `windows_aarch64_msvc` | 0.52.6 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_aarch64_msvc/0.52.6 |
| `windows_i686_gnu` | 0.42.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_i686_gnu/0.42.2 |
| `windows_i686_gnu` | 0.52.6 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_i686_gnu/0.52.6 |
| `windows_i686_gnullvm` | 0.52.6 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_i686_gnullvm/0.52.6 |
| `windows_i686_msvc` | 0.42.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_i686_msvc/0.42.2 |
| `windows_i686_msvc` | 0.52.6 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_i686_msvc/0.52.6 |
| `windows_x86_64_gnu` | 0.42.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_x86_64_gnu/0.42.2 |
| `windows_x86_64_gnu` | 0.52.6 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_x86_64_gnu/0.52.6 |
| `windows_x86_64_gnullvm` | 0.42.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_x86_64_gnullvm/0.42.2 |
| `windows_x86_64_gnullvm` | 0.52.6 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_x86_64_gnullvm/0.52.6 |
| `windows_x86_64_msvc` | 0.42.2 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_x86_64_msvc/0.42.2 |
| `windows_x86_64_msvc` | 0.52.6 | `MIT OR Apache-2.0` | https://crates.io/crates/windows_x86_64_msvc/0.52.6 |
| `winnow` | 0.5.40 | `MIT` | https://crates.io/crates/winnow/0.5.40 |
| `winnow` | 1.0.5 | `MIT` | https://crates.io/crates/winnow/1.0.5 |
| `winreg` | 0.56.0 | `MIT` | https://crates.io/crates/winreg/0.56.0 |
| `wiremock` | 0.6.5 | `MIT/Apache-2.0` | https://crates.io/crates/wiremock/0.6.5 |
| `wit-bindgen` | 0.57.1 | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://crates.io/crates/wit-bindgen/0.57.1 |
| `writeable` | 0.6.4 | `Unicode-3.0` | https://crates.io/crates/writeable/0.6.4 |
| `wry` | 0.57.1 | `Apache-2.0 OR MIT` | https://crates.io/crates/wry/0.57.1 |
| `x11` | 2.21.0 | `MIT` | https://crates.io/crates/x11/2.21.0 |
| `x11-dl` | 2.21.0 | `MIT` | https://crates.io/crates/x11-dl/2.21.0 |
| `xattr` | 1.7.0 | `MIT OR Apache-2.0` | https://crates.io/crates/xattr/1.7.0 |
| `yoke` | 0.8.4 | `Unicode-3.0` | https://crates.io/crates/yoke/0.8.4 |
| `yoke-derive` | 0.8.4 | `Unicode-3.0` | https://crates.io/crates/yoke-derive/0.8.4 |
| `zbus` | 5.19.0 | `MIT` | https://crates.io/crates/zbus/5.19.0 |
| `zbus_macros` | 5.19.0 | `MIT` | https://crates.io/crates/zbus_macros/5.19.0 |
| `zbus_names` | 4.3.5 | `MIT` | https://crates.io/crates/zbus_names/4.3.5 |
| `zcheapstr` | 1.2.0 | `MIT` | https://crates.io/crates/zcheapstr/1.2.0 |
| `zerocopy` | 0.8.63 | `BSD-2-Clause OR Apache-2.0 OR MIT` | https://crates.io/crates/zerocopy/0.8.63 |
| `zerocopy-derive` | 0.8.63 | `BSD-2-Clause OR Apache-2.0 OR MIT` | https://crates.io/crates/zerocopy-derive/0.8.63 |
| `zerofrom` | 0.1.8 | `Unicode-3.0` | https://crates.io/crates/zerofrom/0.1.8 |
| `zerofrom-derive` | 0.1.8 | `Unicode-3.0` | https://crates.io/crates/zerofrom-derive/0.1.8 |
| `zeroize` | 1.9.1 | `Apache-2.0 OR MIT` | https://crates.io/crates/zeroize/1.9.1 |
| `zeroize_derive` | 1.5.0 | `Apache-2.0 OR MIT` | https://crates.io/crates/zeroize_derive/1.5.0 |
| `zerotrie` | 0.2.5 | `Unicode-3.0` | https://crates.io/crates/zerotrie/0.2.5 |
| `zerovec` | 0.11.9 | `Unicode-3.0` | https://crates.io/crates/zerovec/0.11.9 |
| `zerovec-derive` | 0.11.7 | `Unicode-3.0` | https://crates.io/crates/zerovec-derive/0.11.7 |
| `zip` | 9.9.0 | `MIT` | https://crates.io/crates/zip/9.9.0 |
| `zlib-rs` | 0.6.8 | `Zlib` | https://crates.io/crates/zlib-rs/0.6.8 |
| `zmij` | 1.0.23 | `MIT` | https://crates.io/crates/zmij/1.0.23 |
| `zune-core` | 0.5.3 | `MIT OR Apache-2.0 OR Zlib` | https://crates.io/crates/zune-core/0.5.3 |
| `zune-jpeg` | 0.5.15 | `MIT OR Apache-2.0 OR Zlib` | https://crates.io/crates/zune-jpeg/0.5.15 |
| `zvariant` | 5.15.1 | `MIT` | https://crates.io/crates/zvariant/5.15.1 |
| `zvariant_derive` | 5.15.1 | `MIT` | https://crates.io/crates/zvariant_derive/5.15.1 |
| `zvariant_utils` | 4.2.0 | `MIT` | https://crates.io/crates/zvariant_utils/4.2.0 |

## Paquetes npm (runtime)

Sólo las `dependencies` de la raíz: son las que entran al bundle que corre en el webview.
Las `devDependencies` (CLI de Angular, TypeScript, vitest, Playwright, jsdom) no se
distribuyen con la app y quedan fuera de esta tabla.

| Paquete | Versión | Licencia | Origen |
|---|---|---|---|
| `@angular/common` | 22.2.4 | `MIT` | https://www.npmjs.com/package/@angular/common/v/22.2.4 |
| `@angular/compiler` | 22.2.4 | `MIT` | https://www.npmjs.com/package/@angular/compiler/v/22.2.4 |
| `@angular/core` | 22.2.4 | `MIT` | https://www.npmjs.com/package/@angular/core/v/22.2.4 |
| `@angular/forms` | 22.2.4 | `MIT` | https://www.npmjs.com/package/@angular/forms/v/22.2.4 |
| `@angular/platform-browser` | 22.2.4 | `MIT` | https://www.npmjs.com/package/@angular/platform-browser/v/22.2.4 |
| `@angular/router` | 22.2.4 | `MIT` | https://www.npmjs.com/package/@angular/router/v/22.2.4 |
| `@tauri-apps/api` | 2.12.4 | `Apache-2.0 OR MIT` | https://www.npmjs.com/package/@tauri-apps/api/v/2.12.4 |
| `@tauri-apps/plugin-dialog` | 2.8.4 | `MIT OR Apache-2.0` | https://www.npmjs.com/package/@tauri-apps/plugin-dialog/v/2.8.4 |
| `@tauri-apps/plugin-opener` | 2.7.2 | `MIT OR Apache-2.0` | https://www.npmjs.com/package/@tauri-apps/plugin-opener/v/2.7.2 |
| `@tauri-apps/plugin-window-state` | 2.5.0 | `MIT OR Apache-2.0` | https://www.npmjs.com/package/@tauri-apps/plugin-window-state/v/2.5.0 |
| `rxjs` | 7.8.2 | `Apache-2.0` | https://www.npmjs.com/package/rxjs/v/7.8.2 |
| `tslib` | 2.9.1 | `0BSD` | https://www.npmjs.com/package/tslib/v/2.9.1 |

## No distribuido por esta app

Estos componentes intervienen en el producto pero **no viajan dentro de los paquetes**
(`.rpm`, `.deb`, `.AppImage`, Flatpak): no se bundlean, no se copian y no se relicencian
acá.

| Componente | Licencia | Cómo se usa |
|---|---|---|
| **ffmpeg** | La del build del sistema (LGPL-2.1-or-later, o GPL si así se compiló) | Se invoca como **subproceso** del sistema, sólo para los formatos que symphonia no decodifica (wma/ape/ofr/tta/spx/mpc y HLS). No se empaqueta ni se enlaza: si falta en `PATH`, la barra de transporte muestra un error claro. |
| **WebKitGTK / GTK 3 / libsoup3 / ALSA / libayatana-appindicator** | Las del sistema (LGPL-2.1-or-later y permisivas, según la distribución) | **Librerías del sistema**: las declara el paquete en `Requires:`. El AppImage las toma del host a propósito y la compuerta `scripts/check-appimage-libs.sh` **prohíbe** bundlearlas; el Flatpak las toma del runtime `org.gnome.Platform`, no las mete en el bundle propio. Ver [BUILD.md](BUILD.md) e [INSTALL.md](INSTALL.md). |
| **MusicBee (instalación de referencia)** | Propietaria, de su autor | **No forma parte de este proyecto**. Se usó sólo como **mapa de funcionalidades y estructura** por análisis estático (evidencias REA en `AGENTS.md` y `odd/tasks/`); no se copió código, assets, skins ni archivos suyos. |

## Alcance y qué puede fallar en la lectura

- La tabla de crates es el **grafo completo** que resuelve `cargo metadata`, no sólo lo
  que entra al binario: pueden aparecer crates que sólo existen por features, por
  plataforma o como dependencia de build o de test. Es **sobre-atribución, nunca
  sub-atribución**: si un crate está en la tabla y no en el binario, el error es de más,
  no de menos.
- Las versiones son las **instaladas o resueltas**, no los rangos del manifiesto: un
  `^22.0.1` aparece con la versión real de `node_modules/`.
- `NOASSERTION` significa que el paquete no declara licencia en su metadato. Se lista
  para que el hueco se vea; no se rellena por suposición.
- Esto es un inventario generado, no asesoría legal. Si aparece una licencia
  incompatible (por ejemplo, un `MPL-2.0` en un crate que se modifica y se
  redistribuye), el arreglo es de dependencias, no de este documento.


# Changelog
All notable changes to this project will be documented in this file. See [conventional commits](https://www.conventionalcommits.org/) for commit guidelines.

- - -
## v3.10.1 - 2026-12-18
#### Bug Fixes
- (**ci**) permisos normalizados del AppDir y secrets del updater en el release

- - -
## v3.10.0 - 2026-12-13
#### Features
- (**backup**) la copia de seguridad lleva y restaura las estrellas - (ddca85a) - White Knight
- (**favoritos**) el ♥ propio de la app, sin servidor - (6227463) - White Knight
- (**favoritos**) el corazón en la barra y en el menú de fila - (9cb5066) - White Knight
- (**favoritos**) la vista muestra este equipo y el servidor - (0e76fe7) - White Knight
- (**podcasts**) importar y exportar suscripciones con OPML - (5331bbf) - White Knight
#### Bug Fixes
- (**podcasts**) la URL del feed ya no muestra la clave del placeholder - (dc7c549) - White Knight
#### Documentation
- agregar LICENSE e inventario de licencias de terceros - (53da33b) - White Knight
- agregar documento de arquitectura - (a3ce799) - White Knight
- catalogar los 153 comandos IPC - (d998c66) - White Knight
- inventariar almacenamiento y eventos del backend - (af67824) - White Knight
- cubrir Preferencias y atajos, agregar guía de contribución - (4a7b01c) - White Knight
#### Tests
- (**podcasts**) fijar el OPML con e2e - (d1a10b6) - White Knight

- - -
## v3.9.4 - 2026-12-10
#### Bug Fixes
- gitignore - (bf64f63) - White Knight

- - -

## v3.9.3 - 2026-12-10
#### Bug Fixes
- (**whats-new**) el dialogo solo anuncia lo que cambia en la app - (ad66ad9) - White Knight
- (**player**) el crossfade no desvanece temas cortos ni queda trabado - (7ac3281) - White Knight
#### Documentation
- (**crossfade**) el rearme sigue al progreso, no a un reloj - (5054eb8) - White Knight

- - -

## v3.9.2 - 2026-12-09
#### Bug Fixes
- (**player**) el crossfade vencido no corta al tema que la cola arranco - (b5187d8) - White Knight
#### Documentation
- (**traps**) la regla 12 — un fallo transitorio no es una negativa estable - (003c3fd) - White Knight

- - -

## v3.9.1 - 2026-12-09
#### Bug Fixes
- (**covers**) la portada se relee cuando el disco externo no respondio - (e0fd9ed) - White Knight

- - -

## v3.9.0 - 2026-12-09
#### Features
- (**cdrip**) disc id de MusicBrainz calculado en Rust y lookup del disco - (abe842b) - White Knight
- (**cdrip**) lectura del TOC desde cd-paranoia - (721b140) - White Knight
- (**cdrip**) extraccion y codificacion de una pista - (8ea21be) - White Knight
- (**cdrip**) tags, caratula de Cover Art Archive y arte embebido en la pista ripeada - (3a08cda) - White Knight
- (**cdrip**) panel de extraccion de CD con comandos IPC y progreso por pista - (3b78955) - White Knight
#### Bug Fixes
- (**update**) comando rpm/deb nombra el paquete de la release - (c79f071) - White Knight
- (**cdrip**) el encode escribe a un .part y solo el exitoso llega al destino - (338223a) - White Knight
- (**cdrip**) relectura del disco al abrir el panel y cancelacion durante el cierre de la ultima pista - (1bdff21) - White Knight
- (**cdrip**) disc id por numero de pista, TOC vacio y date validados en el plan - (c0bbd60) - White Knight
- (**cdrip**) disc_id y toc_param rechazan el TOC que no pueden expresar - (c58f67c) - White Knight
- (**cdrip**) el guard del TOC exige pistas 1..99 en ambos ejes - (cc67215) - White Knight
#### Documentation
- (**odd**) park the measurement list and linux parity candidates - (492f48f) - White Knight
- (**odd**) task index defers to the parked doc verbatim - (a70d5e9) - White Knight
- (**user-guide**) el rpm de la release lleva guion, no guion bajo - (3c4d001) - White Knight
- (**cdrip**) T3 VGMdb diferido y estado tras el review nativo - (9441391) - White Knight
- (**cdrip**) cierre de la feature con evidencia y pendientes de campo - (48435ec) - White Knight
- (**cdrip**) correccion del review del panel y su validacion pausada - (7471aa1) - White Knight
#### Tests
- (**e2e**) las lecturas post-accion esperan el repaint agendado - (5554c5b) - White Knight

- - -

## v3.8.0 - 2026-12-05
#### Features
- (**favorites**) unstar from the row menu - (989a01c) - White Knight
- (**artist**) covers carry the multi-mark contract - (72ad7f1) - White Knight
- (**artist**) shift ranges over the cover grid - (244e26c) - White Knight
- (**podcasts**) episode list answers the selection contract - (3e18080) - White Knight
- (**radio**) all three lists answer the selection contract - (ade92ce) - White Knight
- (**internet**) audius and soundcloud lists answer the selection contract - (016e41f) - White Knight
- (**theme**) drop misty-rose, tropicana and vintage - (033ac13) - White Knight
#### Bug Fixes
- (**favorites**) keep confirmed unstars on a partial failure - (0f64eac) - White Knight
- (**artist**) capture the menu before awaiting songs - (5913c9b) - White Knight
- (**selection**) row handlers ignore the post-contextmenu click - (f4a8126) - White Knight
- (**settings**) selects show the active option on reopen - (2bbb78c) - White Knight
#### Documentation
- (**agents**) commit titles are short and imperative - (4e204d8) - White Knight
- sync README, user guide and AGENTS with the current app - (6d05478) - White Knight
#### Tests
- (**internet**) pin the family play gesture on audius rows - (9984e70) - White Knight

- - -

## v3.7.0 - 2026-12-04
#### Features
- (**player**) dispatch desktop (MPRIS) control requests from the frontend owner - (ded5e03) - White Knight
- (**mpris**) announce the player on the session bus, controls route to the frontend - (97afd9b) - White Knight
- (**playlists**) export and import device playlists as M3U8 - (416b6b1) - White Knight
- (**selection**) extend the contract to Favorites and server search results - (00854ea) - White Knight
- (**theme**) seven themes from the user's three palettes - (553b192) - White Knight
#### Bug Fixes
- (**library**) make the scan claim atomic so a live walk is never read as a quick-check hit - (12a1a11) - White Knight
- (**frontend**) make silent failures speak — the 48 empty-catch audit closes - (e0d8f42) - White Knight
- (**library**) reclaim the claim before a forced walk that follows a quick-check hit - (561a512) - White Knight
- (**mpris**) close the seven review advisories (T6 polish) - (bc51d29) - White Knight
- (**mpris**) conform to the spec surface and mirror shuffle/repeat from the window - (d21162e) - White Knight
- (**album**) extended selection on the server album page, menu acts on it - (3731df3) - White Knight
- (**local**) Ctrl+A marks the tracks the view on screen shows, not the library - (ece8f88) - White Knight
- (**mpris**) close the T9 advisories — snapshot pair, honest annotations, strict set-shuffle - (e45c40b) - White Knight
#### Documentation
- (**tasks**) record the reviewable slice boundaries on chore/review-debt-3.6.1 - (06eb484) - White Knight
- (**mpris**) record the session-bus runtime evidence (identity, status, Next, introspect) - (f72f3bc) - White Knight
- (**mpris**) close the unit with verifier and native-review evidence - (b5ccf57) - White Knight
- (**tasks**) M3U8 import/export feature spec (S1-S4, T1-T4) - (7f86327) - White Knight
- (**tasks**) defer the native review of the M3U unit until its work-unit commit - (3a0c7ee) - White Knight
- (**playlists**) close the M3U unit with verification evidence - (ba47936) - White Knight
- (**mpris**) plan the T6 polish unit from the review advisories - (0c34c18) - White Knight
- (**mpris**) defer the T6 candidate review until its work-unit commit - (e8d3e87) - White Knight
- (**mpris**) spec S6 conformance + shuffle/repeat mirror (T7/T8) - (7e764ae) - White Knight
- (**mpris**) close T7/T8 with live-bus evidence, list T9 advisories - (d2fada3) - White Knight
- (**mpris**) record the independent verifier verdict (7/7 MET) for T7/T8 - (2aaef71) - White Knight
- (**tasks**) server album page selection spec (S1-S6) for the reported bug - (471697e) - White Knight
- (**tasks**) defer the selection-unit candidate review until its work-unit commit - (16569b4) - White Knight
- (**tasks**) server selection family spec (S1-S4) - (74a7170) - White Knight
- (**tasks**) record the user's declined native review for the selection family candidate - (026cc1f) - White Knight
#### Tests
- (**frontend**) prove the second poll actually polls (review advisory R3-003) - (216d845) - White Knight
- (**angular**) isolate vitest spec files to kill the cross-file mock flake - (e3e3430) - White Knight
- (**selection**) adopt the verifier's four durable probes (zz-verify) - (0cb30be) - White Knight

- - -

## v3.6.0 - 2026-12-03
#### Features
- (**theme**) add the café and sakura palette as five themes - (0ab90f5) - White Knight
- (**diagnostics**) make an unbounded error path impossible to leave unnoticed - (a2688dc) - White Knight
- (**scripts**) measure leaks instead of hoping there are none - (9a7bed0) - White Knight
- (**updates**) never send anyone to the project's Forgejo - (67ebcfd) - White Knight
#### Bug Fixes
- (**ci**) write the updater manifest against the public origin - (2c3ff57) - White Knight
- (**player**) bound the one loop-reachable error path, accept the other twelve in writing - (f080bb1) - White Knight
- (**player**) never block startup on a wedged audio device - (c7cef35) - White Knight
- (**player**) a failed reopen keeps the stream that was working - (391ddb9) - White Knight
- (**player**) a dead-but-open stream is not a stream to keep - (a8427b5) - White Knight
- (**commands**) read the catalog off the window's thread - (c467dcc) - White Knight

- - -

## v3.5.0 - 2026-12-03
#### Features
- (**shell**) show what changed the first time a version runs - (6be13ed) - White Knight

- - -

## v3.4.0 - 2026-12-03
#### Features
- (**settings**) check for updates from the About card, and stop printing the data path - (e7cfe32) - White Knight

- - -

## v3.3.2 - 2026-12-03
#### Bug Fixes
- (**ci**) push branch and tag together, and fail when the branch push fails - (6e63796) - White Knight

- - -

## v3.3.1 - 2026-12-03
#### Bug Fixes
- (**ci**) pass the release tag through the environment, not into the script body - (aabe28b) - White Knight

- - -

## v3.3.0 - 2026-12-02
#### Features
- (**library**) schema v4 with the dirs and roots tables - (74da5d5) - White Knight
- (**library**) answer the startup scan from the catalog, prune only on request - (51b1b2d) - White Knight
- (**updates**) notify when a newer release is published on Forgejo - (9efa66d) - White Knight
- (**internet**) replace the Deezer panel with Audius - (8c2cf77) - White Knight
- (**shell**) paint the boot overlay before Angular boots - (4d2328f) - White Knight
- (**updates**) install the AppImage from the signed release, show the package command elsewhere - (79ade13) - White Knight
#### Bug Fixes
- (**renderer**) paint with Skia on the CPU on NVIDIA proprietary Wayland - (58024be) - White Knight
- (**library**) keep the configured spelling of a root - (a8b1042) - White Knight
- (**library**) only a dangling symlink hides a subtree, and the guard reads the root identity - (d51fc8a) - White Knight
- (**soundcloud**) play HLS-only tracks instead of calling them previews - (9e3f659) - White Knight
- (**updates**) require the exact archive name in the update gate - (7b4c20b) - White Knight
- (**updates**) keep the progress button visible and block a second install - (e3935d5) - White Knight
- (**updates**) follow the package that owns the install, and never call a restart failure an install failure - (30f29b2) - White Knight
#### Documentation
- (**library**) record the quick-scan policy and stop the phantom scan banner - (0fdb474) - White Knight

- - -

## v3.2.1 - 2026-12-01
#### Bug Fixes
- (**appimage**) stop shipping WebKit and let the host provide it - (9cdce34) - White Knight

- - -

## v3.2.0 - 2026-12-01
#### Features
- (**renderer**) make the GPU path the automatic one and let the user choose - (780163e) - White Knight
#### Performance
- (**queue**) paint a window of rows instead of the whole queue - (8fdff06) - White Knight
- (**table**) paint resolved row fields instead of calling per cell - (365e28a) - White Knight
- (**library**) stop walking the tracks for ordering and filter changes - (0ca19a8) - White Knight
- (**library**) let off-screen album blocks skip layout and paint - (23cb467) - White Knight
- (**library**) mount an album block's tracks when it comes near the viewport - (b69031d) - White Knight
#### Documentation
- (**odd**) measure the frontend perf work and the disk footprint - (e8b4b7d) - White Knight

- - -

## v3.1.0 - 2026-11-24
#### Features
- (**local**) give the cover expander an album header and playlist action - (e6584a1) - White Knight
- (**local**) extended-select artists and play their combined albums - (bf3df66) - White Knight
- (**queue**) keep the local playhead and history visible - (1982e24) - White Knight
#### Bug Fixes
- (**player**) a fade that lost the output lets the manual track keep it - (4d68772) - White Knight
- (**queue,player**) follow the playhead when prefetching and keep the chosen track audible - (816ace0) - White Knight
#### Documentation
- (**odd**) the log of the local polish pass - (eb0e36c) - White Knight
- (**odd**) record the native review outcome and its follow-up fixes - (0441862) - White Knight

- - -

## v3.0.0 - 2026-11-21
#### Features
- (**tags**) replace and remove an embedded cover - (2470894) - White Knight
- (**tags**) the Portada tab is the cover surface - (8659878) - White Knight
- (**player**) the transport bar draws the track's envelope - (53af54e) - White Knight
- (**tags**) the editor's Ajustes tab decides which fields it shows - (9e5b280) - White Knight
- (**tags**) read and write the file's custom tags - (7eb01ff) - White Knight
- (**tags**) the Etiquetas tab edits the file's custom tags - (a849ce5) - White Knight
- (**menu**) Send To on the row menu — convert a copy or sync a device - (210aaa5) - White Knight
- (**tags**) the Orden tab, and the sort value lives in the file - (c84049a) - White Knight
- (**tags**) the Orden tab shows the sort values the file already has - (916a870) - White Knight
- (**prefs**) choose the wave or the plain bar, the top-rated threshold and the releases URL - (14720ae) - White Knight
- (**player**) shuffle reorders the visible queue, bookmarks confirm, and Ctrl+P plays - (5989d2e) - White Knight
- (**library**) the star rating becomes a way to search and choose - (ac7a94f) - White Knight
- (**packaging**) the AppImage installs its own menu entry and the Flatpak ships from a self-hosted repo - (c3fca78) - White Knight
#### Bug Fixes
- (**tags**) removing an album's cover really clears the cards - (8accdf9) - White Knight
- (**tags**) one authority decides which custom tags can be saved - (c98e924) - White Knight
- (**tags**) the alias block is format-aware, and the sello is readable again - (4d7136d) - White Knight
- (**tags**) the sello read and the sello clear finally agree - (36bd740) - White Knight
- (**menu**) the convert entry names the format it will use - (c8e80d7) - White Knight
- (**player**) a stale position poller stops when another track takes the sink - (a99f6bf) - White Knight
#### Refactoring
- (**sync**) one home for the device-sync template - (fb38e0b) - White Knight
#### Documentation
- (**odd**) open the 3.0 feature document - (508abf5) - White Knight
- (**3.0**) the tag dialog, the wave bar and what is still missing - (93b37da) - White Knight
- (**odd**) close the 3.0 feature log - (15bf349) - White Knight
- (**odd**) the logs of what came out of testing the 3.0 - (3e8e869) - White Knight

- - -

## v2.8.0 - 2026-11-18
#### Features
- (**player**) waveform peaks for the DJ platters - (15df23d) - White Knight
- (**dj**) draw the record's envelope under each platter - (35c0bac) - White Knight
#### Documentation
- (**readme**) the logo, what the app does today, and four claims that had aged - (b277aad) - White Knight
- (**readme**) center the logo - (ce7cdfb) - White Knight

- - -

## v2.7.0 - 2026-11-17
#### Features
- (**local**) wider rail, visible hover on selection, ctrl+click albums - (cf93cf2) - White Knight
- (**agents**) selection contract skill + persistent selected style in blocks - (fd5a0e8) - White Knight
- (**local**) full extended-selection gestures on every list - (175455f) - White Knight
- (**app**) declarative key claims between focused controls and hotkeys - (55dbe60) - White Knight
- (**local**) full album context menu on covers — the feature hierarchy rule - (bcc2ae7) - White Knight
- (**server**) album context menu on Navidrome covers, artist page on the shared grid - (560595f) - White Knight
- (**local**) panel covers expand in place — the navigation hack is gone - (fdbc86d) - White Knight
- (**local**) the covers expander is fused with its cover - (06895e0) - White Knight
- (**local**) the covers expander opens as an accordion modal - (e681005) - White Knight
- (**local**) covers follow MusicBee's extracted contract - (9884d10) - White Knight
- (**local**) panel Sort By menu and Group By First Letter (from MusicBee) - (f679092) - White Knight
- (**local**) cover click is a setting (mark default), covers sort menu, browser on - (7db6463) - White Knight
- (**radio**) station create, edit and delete on both targets - (5fd0df0) - White Knight
- (**rust**) the inbox reads the catalog, not the disk - (b2c16a1) - White Knight
- (**ui**) the shared table and row menu take view-owned actions - (9ce291c) - White Knight
- (**inbox**) the newest files get a screen - (0df4683) - White Knight
- (**collection**) album header facts align in columns - (10ab5fc) - White Knight
- (**rust**) artwork is served at the size the surface paints - (01db2ef) - White Knight
- (**rust**) the thumbnail cache is named by its bytes and swept on startup - (e9b55c2) - White Knight
- (**audio**) pick the output device and ask it for the file's own rate - (72ef791) - White Knight
- (**settings**) the audio page names the device and tells the truth about it - (b616c4e) - White Knight
- (**audio**) exclusive mode opens the file's own PCM through libasound - (3fd05cb) - White Knight
- (**settings**) the exclusive switch says what it costs, and survives a null IPC - (6e5fd71) - White Knight
- (**audio**) multichannel with a documented downmix and a gated passthrough - (62db7e1) - White Knight
- (**settings**) the audio page names the layout and the mixing - (2c2f93c) - White Knight
- (**ui**) arrow keys walk every list - (a406e7e) - White Knight
- (**tags**) write a looked-up cover into the files - (52daf26) - White Knight
- (**dj**) two decks, a crossfader and a per-deck bass cut - (ca64377) - White Knight
- (**settings**) check for updates, and the day's notes - (18d0cb9) - White Knight
#### Bug Fixes
- (**local**) hover on selected rows was overridden by a duplicate rule - (575adc5) - White Knight
- (**local**) a plain click selects its row, so Ctrl+click starts from it - (2fc0caf) - White Knight
- (**local**) hover on a plain row paints an edge again - (49284cf) - White Knight
- (**app**) Escape cancels, it never navigates - (6fc8b24) - White Knight
- (**local**) the covers expander no longer jitters the grid - (f2bc277) - White Knight
- (**local**) the covers expander overlays instead of reflowing the grid - (8fca602) - White Knight
- (**local**) the covers expander respects the covers width - (c288691) - White Knight
- (**covers**) the grid window measures the screen, not its content - (a0d4e38) - White Knight
- (**ui**) the selection bar belongs to a multi-row selection - (6b0f882) - White Knight
- (**local**) a cover click opens the album again - (3e1e747) - White Knight
- (**player**) resume the track when the audio device dies - (1688d6b) - White Knight
#### Performance
- (**covers**) artwork is per album key, painted at the size of the card - (ec2928f) - White Knight
- (**covers**) record why the URL transport was reverted, and pin the data URI - (1cd8df1) - White Knight
#### Refactoring
- (**rust**) drop the IPC commands nothing calls - (b9700cb) - White Knight
#### Documentation
- the maps describe the app that ships - (afa661d) - White Knight
- the inbox has a screen again - (f4695cd) - White Knight
- (**roadmap**) the test counts match the suite - (0078d15) - White Knight
- (**odd**) L194 records the two reported bugs - (064659c) - White Knight
- (**design**) the system, the MusicBee evidence, three library directions - (d507549) - White Knight
- (**odd**) L197 closes the dense handoff - (fec2318) - White Knight
- the two dev machines, named, and what the software renderer costs - (26e3c32) - White Knight
- (**odd**) L199 measures the fast renderer on machine A - (7e92a9c) - White Knight
- (**odd**) L200 could not reproduce L199's CPU spike, and the render loop is ruled out - (b2c7a0f) - White Knight
- (**odd**) L201 finds the spike in Skia's software raster, not in JS - (b6923d5) - White Knight
- (**odd**) S8 names the repaint fix and its measurable criterion - (258decd) - White Knight
- (**odd**) L202 measures the fix — 79% less CPU, spike down to 3s - (736bffd) - White Knight
- (**odd**) L203 records the URL transport as a measured no, and what stayed - (7dc2160) - White Knight
- which MusicBee features have a Linux equivalent, with the evidence - (aa7cc99) - White Knight
- (**odd**) S9 pins the audio decision — shared transport with the file's own rate - (1e103e8) - White Knight
- (**odd**) L204 closes the audio device and native-rate work - (c5f7b80) - White Knight
- (**odd**) S10 pins what exclusive mode must do and what it costs - (f66f119) - White Knight
- (**odd**) L205 lands exclusive mode and records what this box cannot do - (a7efd83) - White Knight
- (**odd**) S11 orders the multichannel work by what can be proven here - (b6a0042) - White Knight
- (**odd**) L206 records that 5.1 was playing as mutilated stereo - (080bb08) - White Knight
- the HDMI verification procedure, parked for when a receiver exists - (4149492) - White Knight
- (**odd**) L208 leaves the day's state ready to resume - (8eb7e89) - White Knight
#### Tests
- (**e2e**) the harness answers the paged library query - (6fc8b19) - White Knight
- (**local**) pin the album-header metadata grid, skipped until it ships - (dd4b444) - White Knight

- - -

## v2.6.0 - 2026-11-14
#### Features
- (**audit**) separate known findings from new ones - (f6ab0ad) - White Knight
- (**audit**) catch false accessibility contracts - (8e8b88b) - White Knight
#### Bug Fixes
- (**lint**) clear the clippy gate that is now mandatory - (fdd4852) - White Knight
- (**player**) give the seek fill a width to scale - (7b773d8) - White Knight
- (**ui**) repair the input rule, persist the volume, and let Escape deselect - (5b956bf) - White Knight
- (**core**) a poisoned lock no longer kills the engine, plus the state audit - (2229633) - White Knight
- (**ui**) report the failures the user caused - (ee3a051) - White Knight
- (**local**) the two filter paths select the same rows again - (e45114a) - White Knight
- (**local**) paginated list cannot repeat or skip rows - (8c36ade) - White Knight
- (**player**) rounded progress ends, and a slider that answers keys - (42973bb) - White Knight
#### Documentation
- (**skill**) write down the UI traps, and check two of them automatically - (3649313) - White Knight

- - -

## v2.5.0 - 2026-11-14
#### Features
- (**local**) expose the paged query over IPC - (6f3626b) - White Knight
- (**local**) the flat list asks the database for pages - (ecad144) - White Knight
#### Bug Fixes
- (**ui**) show the pointer on a selected row - (862c71e) - White Knight
- (**ui**) do not animate the scroll containers - (8688ec3) - White Knight
- (**local**) one ordering key for the list and for playback - (9a442ea) - White Knight
#### Performance
- (**player**) glide the progress bar with transform, and tokenise durations - (bdd29cd) - White Knight
#### Refactoring
- (**css**) adopt Sass for the theme map and the repeated patterns - (36e5baf) - White Knight

- - -

## v2.4.1 - 2026-11-14
#### Bug Fixes
- (**local**) never leave the album grid blank when the list shrinks - (741718d) - White Knight
#### Documentation
- (**ci**) clippy can vanish silently, and that is how dead code slipped through - (943ddb6) - White Knight

- - -

## v2.4.0 - 2026-11-14
#### Features
- (**library**) keep the catalog in SQLite and detect changes per file - (729bf66) - White Knight
- (**library**) ratings in the database and a paged query for the flat list - (c097e05) - White Knight
- (**library**) deterministic ordering keys and grouped pages - (cc168e6) - White Knight
#### Bug Fixes
- (**library**) report progress while the scan is still counting - (0fe9661) - White Knight
- (**local**) request the rail's covers, not the whole filtered library - (a03ff62) - White Knight
- (**ui**) paint rail thumbnails eagerly - (f3cda48) - White Knight
- (**player**) report a dead audio device instead of playing into it - (739c574) - White Knight
- (**player**) reopen the audio device instead of dying with it - (a8fd46c) - White Knight
- (**library**) index the ordering keys, and group by the album artist - (06214ac) - White Knight
- (**ci**) stop attaching every old version's bundles to a new release - (900a41a) - White Knight
#### Performance
- (**library**) cache embedded cover artwork in an LRU - (7a8bc96) - White Knight
- (**shell**) keep the two libraries alive across tab switches - (752d534) - White Knight
- (**local**) window the album grid instead of painting every cover - (c888169) - White Knight
- (**library**) cache tags on disk and re-read only what changed - (5b113c5) - White Knight
- (**state**) hold one library array instead of one per consumer - (6a8f6f0) - White Knight
- (**library**) share the track list instead of copying it - (97c2b9a) - White Knight
- (**covers**) thumbnails at 300px, cached on disk by content hash - (851999f) - White Knight
#### Refactoring
- (**local**) one owner for artwork, asked for by what is painted - (97d352c) - White Knight
#### Documentation
- handoff plan for the 16k-library verification machine - (2de9c7c) - white-knight
- (**tasks**) record plan C, the silent scan count and this round's numbers - (92aa91e) - White Knight
- (**tasks**) record the performance round, the revert and the measurement lessons - (0546abc) - White Knight
- record the artwork and audio work, and park the remaining ideas as possible - (73716d2) - White Knight
- paging layer is ready; record what is left on the Angular side - (f535701) - White Knight

- - -

## v2.3.0 - 2026-11-13
#### Features
- (**library**) background scanning with progress and re-scan - (477c9b4) - white-knight

- - -

## v2.2.0 - 2026-11-13
#### Features
- (**ui**) the tab opener matches the slanted tab shape - (ccdab3e) - white-knight
- (**ui**) artist rail context menu, album-block actions, editor alignment - (66a2d4a) - white-knight
- (**local**) selection gestures in the album and tracks blocks - (fced1df) - white-knight
- (**local**) merge the covers view into Album and Tracks - (eac1925) - white-knight
- (**ui**) name the views by shape and drop the duplicated switch - (e31dcac) - white-knight
- (**ui**) united slanted switcher, instant view switching, three views removed - (04e5d60) - white-knight
- (**library**) artist context menu in the server library - (fa0e662) - white-knight
- (**ui**) a grouped track menu with header, rating and search submenu - (e604511) - white-knight
- multi-folder library, equalizer shortcut and the new keyboard actions - (4562016) - white-knight
- (**settings**) label every keyboard action in the shortcuts page - (545577d) - white-knight
- (**packaging**) audio MIME types and a standalone desktop entry - (e955e51) - white-knight
#### Bug Fixes
- (**ui**) inputs no longer overflow their cards - (913482d) - white-knight
- (**ui**) context menus clamp inside the viewport - (cf38c63) - white-knight
- (**ui**) the panel display switch uses the global segmented control - (022fa75) - white-knight
- (**local**) keep the view and panel display in the URL - (69f504c) - white-knight
- (**ui**) the panel menu only offers the controls of the current view - (5c1d20f) - white-knight
- (**ui**) unclipped slanted chips and a hover transition - (31f1ee0) - white-knight
- (**player**) server songs carry their cover and metadata - (b5b2ac1) - white-knight
- (**settings**) center the remove cross inside its button - (754cae6) - white-knight
- (**settings**) the folder cross is not a card button - (c0ae42b) - white-knight

- - -

## v2.1.0 - 2026-11-12
#### Features
- (**branding**) new application icon set - (0e2992c) - white-knight
- (**shell**) per-tab navigation stacks - (9631a92) - white-knight
- (**local**) automatic cover lookup for albums without embedded art - (61b2012) - white-knight
- (**playlists**) drive the playlist detail from the URL - (f1bba2e) - white-knight
- (**shell**) per-tab filter and scroll memory - (ffd8949) - white-knight
- (**ui**) slanted tabs and theme-aware scrollbars - (3d60c85) - white-knight
- (**audio**) more EQ presets and genre-following auto mode - (978edb0) - white-knight
- (**internet**) embed the official Deezer widget player - (8b47c3f) - white-knight
- (**internet**) open deezer tracks in the browser instead of embedding the widget - (eef355a) - white-knight
- (**internet**) one-click SoundCloud app registration; drop the failing artifacts step - (b3af72b) - white-knight
#### Documentation
- record the 2.0.0 release outcome and the artifact-step failure - (b3cc0bf) - white-knight
- log the per-tab stacks work - (db5a898) - white-knight
- the 2.1 list is complete, the dock cycle was verified - (58e5e33) - white-knight
#### Tests
- (**internet**) update the deezer preview test to the widget contract - (9dcaf12) - white-knight

- - -

## v2.0.0 - 2026-11-11
#### Features
- (**ui**) MusicBee-style Album and Tracks panel - (ddcb56a) - white-knight
- (**ui**) real MusicBee Album and Tracks panel and queue thumbnails - (bbc1ee6) - white-knight
- (**ui**) MusicBee Preferences dialog and tab history - (57b1152) - white-knight
- (**ui**) split multi-disc albums per disc and separate the two columns - (3324963) - white-knight
- (**ui**) MusicBee menu bar and a Lucide icon set without dependencies - (f88ee79) - white-knight
- (**lyrics**) synced LRC playback with online lookup and sidecar saving - (6638d83) - white-knight
- (**radio**) open Radio Browser directory with local favorites - (c03db7f) - white-knight
- (**ui**) MusicBee Album Covers grid view - (47c2257) - white-knight
- (**internet**) optional SoundCloud search and windowed track list - (58cf08d) - white-knight
- (**playback**) now playing assistant, Auto-DJ and bookmarks - (de92699) - white-knight
- (**ui**) align the track table, isolate panel headers and rebuild Auto-DJ - (9975833) - white-knight
- (**ui**) Auto-DJ panel and a real server library view - (7fa663d) - white-knight
- (**settings**) editable keyboard shortcuts and a pending-work note - (f14f985) - white-knight
- (**player**) skip-track rules and a statistics view - (d58a3e9) - white-knight
- (**internet**) Deezer search through the public API - (d0a7076) - white-knight
- (**player**) playlist mixer, auto-shutdown and config backup - (7c8d126) - white-knight
- custom view tabs, genre hierarchy, file converter and device sync - (1f47f03) - white-knight
- (**ui**) motion baseline for popovers, dialogs and view changes - (33b9faf) - white-knight
- (**ui**) interior focus rings, a shared spinner and a smoother seek bar - (e8d7dbc) - white-knight
- (**library**) Album and Tracks for the server library - (08c7582) - white-knight
- (**collection**) share the Album and Tracks panel between libraries - (b115fce) - white-knight
- (**theme**) thirteen new themes and a completeness guard - (cbdf46a) - white-knight
- (**renderer**) choose the WebKit renderer per GPU family - (ee48653) - white-knight
- (**playlists**) square cards, in-app dialogs and server delete - (01e7488) - white-knight
- (**playlists**) add the selected tracks to a playlist - (7e74e5b) - white-knight
- (**local**) artist-first navigation, like the server library - (3b084b8) - white-knight
- (**tags**) MusicBee's properties dialog, and row menus everywhere - (48dd8b6) - white-knight
- (**local**) navigate artists without leaving the mode - (e2475fb) - white-knight
- (**local**) album level with the server's header, actions and row tools - (d990d9b) - white-knight
- (**local**) artist stack in the URL, so the history arrows drive it - (327bbf0) - white-knight
- (**album**) disc separators, total duration and the artist header rule - (773eb47) - white-knight
- (**covers**) clicking a cover opens the album's tracks inline - (3cd2d71) - white-knight
- (**local**) artist context menu and find-by-artist/album - (9c0717b) - white-knight
- (**local**) all-artists row and row tools in playlists - (ffcf71a) - white-knight
- (**shortcuts**) Ctrl+T, Alt+Enter, Alt+1..5, Escape back and keyboard row navigation - (61c1bef) - white-knight
- (**ui**) click marks a row and double click plays, like MusicBee - (ed0f23f) - white-knight
- (**local**) selection gestures in the album page and the cover sheet - (e020850) - white-knight
- (**tools**) add a PSS-based memory report script - (cec6c51) - white-knight
#### Bug Fixes
- (**parity**) order album groups by disc/track and drop the global sidebar - (78cb83f) - white-knight
- (**ui**) stop WebKit from clipping select labels - (35d67e3) - white-knight
- (**queue**) reversible sort, switchable numbering; server covers play on click - (6b9fdf5) - white-knight
- (**ui**) close the panel menu when the layout changes - (fe9e085) - white-knight
- (**panel**) constant height, clickable queue rows, visible numbering and stars - (5f4bffd) - white-knight
- (**player**) show each track's own artist in the transport - (f88d780) - white-knight
- (**ui**) restore the album panel layout after the extraction - (000d6dc) - white-knight
- (**shell**) the + menu was clipped by the scrolling tab strip - (afc9f7e) - white-knight
- (**shell**) keep the search on the right and move the tabs to their own row - (21ba100) - white-knight
- (**shell**) move the history arrows next to the brand - (660e1fa) - white-knight
- (**ui**) bind selects by value instead of the option flag - (4c77ae6) - white-knight
- (**audio**) ask for a 2048-sample output buffer - (96fe0f1) - white-knight
- (**audio**) pre-roll 800 ms outside the audio callback - (82299ef) - white-knight
- (**ui**) never show the WebView context menu - (33395f6) - white-knight
- (**ui**) the cover grid scrolls and hover is instant - (adbf4c2) - white-knight
- (**local**) row menu anywhere, add-to-playlist and a tag modal - (bc293a1) - white-knight
- (**tags**) center the dialog without transform - (dff372f) - white-knight
- (**local**) the artist view had extra chrome the server does not - (ca84e41) - white-knight
- (**local**) the filter narrows albums too, and the smart-save bar stays in list mode - (74fcc39) - white-knight
- (**local**) the artist rail follows the filter - (91efe78) - white-knight
- (**filter**) add a clear button and stop the stale-filter trap - (f06b352) - white-knight
- (**theme**) menus follow the tokens and native widgets get the right scheme - (c943edf) - white-knight
- (**shell**) quit works, menus frame wrapped labels, settings leaves the + menu - (f0ccf08) - white-knight
- (**ui**) detect double click manually, WebKit does not always fire it - (abcdc39) - white-knight
- (**ui**) album blocks click contract, 5-star rows and a live rating in the bar - (6883c7f) - white-knight
- (**local**) keep the native dblclick as a safety net on album rows - (a21a544) - white-knight
- (**ui**) theme-aware headings and a rebuilt album covers sheet - (ce0b493) - white-knight
- (**ui**) stop the panel band from being squeezed under the tab bar - (a439861) - white-knight
#### Performance
- (**rust**) optimise dependencies in the dev profile - (a1d2bbf) - white-knight
- stop forcing the software renderer, and batch server covers - (d5a8d37) - white-knight
#### Refactoring
- (**ui**) share the cover grid and album blocks between both libraries - (8fd082c) - white-knight
- (**ui**) one navigation strip and a shared filter box - (974d3db) - white-knight
- (**rust**) split commands.rs by domain without touching the IPC contract - (42bda5a) - white-knight
- (**rust**) split the player engine into engine, decode and tests - (f55b68a) - white-knight
- (**fe**) move playback settings and library caches out of the player - (cf8d2f5) - white-knight
- (**ui**) one time formatter and one filter language - (636c77d) - white-knight
- (**local**) extract the library state into LocalLibrary - (50fc2bd) - white-knight
- (**local**) extract the track table into its own component - (e97e993) - white-knight
- (**collection**) share the toolbar between both libraries - (36a0609) - white-knight
- (**rust**) split the subsonic module - (c6f13fb) - white-knight
- (**player**) move the queue algebra into api/queue.ts - (55aff8f) - white-knight
- (**player**) move the queue state into a QueueStore - (7440f82) - white-knight
- (**i18n**) one file per language, plus the guards it was missing - (44bf794) - white-knight
- rename the app identity from musicbeebeat to G Music - (992b763) - white-knight
#### Documentation
- plan 2.x for lyrics, internet sources, open radio and a modern UI - (663c8d2) - white-knight
- lock 2.x decisions and specify the Album and Tracks UI parity - (41cb294) - white-knight
- inventory MusicBee preferences and panel menus from the binary - (a094180) - white-knight
- note the Preferences entry point and queue thumbnails - (25ef2bc) - white-knight
- (**release**) record the deb bundle in the contract - (a4d65dd) - white-knight
- tidy the commands/ entry - (5d4c38d) - white-knight
- phase 4 review with measured debt and priorities - (cb22ee1) - white-knight
- record where the local view refactor stands - (cb0de2d) - white-knight
- correct the local view line counts - (0693afa) - white-knight
- prepare the 2.0 release - (075ed88) - white-knight
- finish the rename in the project brief - (dbb1604) - white-knight
- record what 2.0 is meant to be - (9731d35) - white-knight
- record the Deezer account findings and the widget plan - (dbbd784) - white-knight
- measure the release binary and record the custom-protocol trap - (17b7259) - white-knight
- record the measured cost of Deezer in the browser - (558a5a0) - white-knight
#### Tests
- (**perf**) measure the windowed list with 10k tracks - (68fbff6) - white-knight

- - -

## v1.2.0 - 2026-11-08
#### Features
- (**audio**) native Opus decoding with opus-pure - (e159ab3) - white-knight

- - -

## v1.1.0 - 2026-11-08
#### Features
- (**ui**) now-playing hero card with artwork and queue summary - (ffbeb49) - white-knight
- (**ui**) album row context menu and field-prefixed filtering - (f3b41f2) - white-knight
- (**ui**) shortcut overlay and drag-and-drop queue reordering - (ad04e37) - white-knight
#### Documentation
- (**ci**) document the runner contract and warn before a release without bundle tools - (0c65f7c) - white-knight
#### Continuous Integration
- never treat the rustup placeholder line as a toolchain - (08e6a6a) - white-knight

- - -

## v1.0.0 - 2026-11-08
#### Features
- (**audio**) 10-band equalizer with live settings, presets and pre-amp - (a4f088a) - white-knight
- (**audio**) real crossfade between two sinks with a live volume ramp - (8169869) - white-knight
- (**audio**) ReplayGain album mode with pre-amp - (0d532c8) - white-knight
- (**i18n**) runtime translations for the shell and transport bar - (a5e10c8) - white-knight
- (**i18n**) translate the main listening flow - (7acd184) - white-knight
- (**audio**) true streaming with timeOffset-based seek - (2fbc61f) - white-knight
- (**ui**) token themes (gruvbox/tokyonight/nord) and header artifacts fix - (c7d21a1) - white-knight
- (**ui**) per-column filters, album sections and density modes - (9153a21) - white-knight
- (**ui**) album artwork from embedded tags + NVIDIA compositing workaround - (ff18c6e) - white-knight
- (**ui**) tabbed right panel with lyrics and a MusicBee column browser - (a3daa20) - white-knight
- (**ui**) queue sorting, named library views and extra shortcuts - (10f33e9) - white-knight
- (**covers**) on-demand artwork lookup cached outside the library - (daba978) - white-knight
- (**ui**) year/rating filters, album-scoped playback, queue order and art column - (93b16b5) - white-knight
- (**player**) rate the current local track from the transport bar - (3f87ac8) - white-knight
- (**ui**) A-Z jump index, global status bar and album play/shuffle - (fe9b251) - white-knight
- (**i18n**) translate the remaining views and restore the missing keys - (7d277dc) - white-knight
- (**ui**) open-view tabs and a Playwright e2e suite - (6e406ba) - white-knight
#### Bug Fixes
- (**player**) retry a truncated server stream once and fall back to raw media - (952477d) - white-knight
- (**ui**) kill theme flash and header flicker, strengthen album view - (75f6b27) - white-knight
- (**library**) stop the rescan loop caused by inotify open events - (4afe8a2) - white-knight
- (**layout**) constrain the shell to the viewport and scroll inside the views - (c06a656) - white-knight
- (**player**) correct repeat and shuffle behaviour - (320de12) - white-knight
- (**player**) stop spurious finish loops and add real previous-track history - (5dfec63) - white-knight
- (**local**) play album groups in disc/track order and fix the group header layout - (1b86f76) - white-knight
#### Documentation
- (**agents**) drop the obsolete playlists-stub limitation - (3a89134) - white-knight
- verify the MusicBee 3.7 setup installer and ignore its binary - (58e68af) - white-knight
- record the REA setup fix and the installer analysis evidence - (d62d8ac) - white-knight
- record the verified 1.0.0 artifacts - (df0d002) - white-knight
#### Continuous Integration
- (**release**) sync app versions and attach rpm + AppImage to the release - (3fd2a9f) - white-knight

- - -

## v0.15.0 - 2026-11-07
#### Features
- (**library**) smart playlist editing, inbox processing, duplicate actions, queue restore - (6f7af71) - white-knight
- (**ux**) editable radio stations, track context menu, compact mode - (472d1bc) - white-knight
- (**organize**) configurable rename template, undo, and OS drag-and-drop import - (3fd854b) - white-knight
- (**server**) multi-library support via getMusicFolders - (322284f) - white-knight
- (**ratings**) local 0-5 star ratings in app-side JSON - (48096c6) - white-knight
- (**server**) multi-server profiles with active-config compatibility - (612c3eb) - white-knight
- (**podcasts**) episode artwork, resume position and offline cache - (562cf39) - white-knight
- (**shell**) tray icon and a clean clippy baseline enforced in CI - (89038ce) - white-knight
- (**rebrand**) rename the app to G-Music and ship rpm + AppImage under a proprietary license - (e48ad2c) - white-knight
#### Bug Fixes
- (**organize**) close data-integrity gaps found by independent verification - (b642488) - white-knight
#### Tests
- (**angular**) vitest setup and PlayerService specs - (0588152) - white-knight

- - -

## v0.14.0 - 2026-11-06
#### Features
- (**quick-batch**) rename UI, per-track playlist add, server-aware search, scrobble rule, extra shortcuts + docs - (a99264f) - White Knight
#### Documentation
- logbook L20 (quick batch + docs set) - (732d125) - White Knight

- - -

## v0.13.0 - 2026-11-06
#### Features
- (**ux**) column toggles, local playlist editing, new-playlist flow, queue reorder, window state - (0908d65) - White Knight
#### Documentation
- logbook L19 (ux batch) - (62fa285) - White Knight

- - -

## v0.12.0 - 2026-11-06
#### Features
- (**player**) shuffle, repeat modes, queue removal - (8173e49) - White Knight
- (**playlists+queue**) server playlist track add/remove; play-next and enqueue - (b2ec91c) - White Knight
#### Documentation
- logbook L18 (organize, playback modes, playlist track ops, transport fix) - (2d8cdb6) - White Knight

- - -

## v0.11.1 - 2026-11-06
#### Bug Fixes
- (**player**) transport bar always visible, no sticky paint flicker - (9c0225d) - White Knight

- - -

## v0.11.0 - 2026-11-06
#### Features
- (**library**) organize files with dry-run plan + apply (MusicBee-style) - (bb77619) - White Knight
- (**comfort**) favorites view, global search, keyboard shortcuts, volume persistence - (79da11d) - White Knight
- (**comfort**) podcasts RSS, playlist rename, scrobble toggle, view persistence - (1373285) - White Knight
#### Documentation
- logbook L17 (comfort batch + podcasts RSS) - (89e19a2) - White Knight

- - -

## v0.10.0 - 2026-11-06
#### Features
- (**local**) group-by artist/album/genre + track info panel - (59d51fe) - White Knight
- (**shell**) MusicBee tabs + dedicated Now Playing view; logbook L16 - (0907062) - White Knight
- (**views**) folder explorer, inbox (recent), radio; MusicBee tabs grow - (c4d9dc9) - White Knight

- - -

## v0.9.0 - 2026-11-06
#### Features
- (**settings**) unified Settings screen (server, folder, transcoder, about) - (53affc7) - White Knight
- (**shell**) MusicBee parity pass — discs, queue panel, stats bar, file column - (b841466) - White Knight

- - -

## v0.7.0 - 2026-11-06
#### Features
- (**library**) smart playlists with tag rules (Batch D) - (f3429a4) - White Knight
- (**library**) multi-rule smart playlist builder (Batch E) - (1db597a) - White Knight
- (**audio**) ReplayGain + gapless; responsive shell; smart rule detail (v0.7.0 batch) - (f6de807) - White Knight

- - -

## v0.6.0 - 2026-11-06
#### Features
- (**local**) instant library filter (MusicBee-style typing filter) - (2c55f43) - White Knight
- (**tags**) extended tag fields + bulk editing (Batch B) - (d9da1c0) - White Knight
- (**library**) smart playlists (saved filters) + auto-rescan watcher (Batch C) - (7928e63) - White Knight

- - -

## v0.5.0 - 2026-11-06
#### Features
- (**codecs**) transcoder fallback via system ffmpeg - (4e6ec3c) - White Knight
- (**ui**) MusicBee-style shell polish - (159c312) - White Knight
- (**tags**) inline tag editor for local files - (80e7b83) - White Knight
#### Bug Fixes
- (**ui**) no inject() inside resource loader (NG0203 broke the root view) - (f770cc6) - White Knight
- (**ui**) exact route matching for the Connect link (no false active state) - (aa16838) - White Knight
#### Documentation
- logbook L15 (transcoders + ui polish + tag editor batch) - (53f4160) - White Knight

- - -

## v0.4.2 - 2026-11-06
#### Bug Fixes
- (**playlist**) register server playlist commands in invoke_handler - (4ff16ea) - White Knight

- - -

## v0.4.1 - 2026-11-06
#### Bug Fixes
- (**ci**) persistent CARGO_TARGET_DIR outside the wiped workspace; audio tests local-only - (8807820) - White Knight

- - -

## v0.4.0 - 2026-11-06
#### Features
- (**playlists**) local device-side playlists - (7d15a02) - White Knight
#### Bug Fixes
- (**release**) drop runner cog dependency; pure git+python bump - (7f7c7dd) - White Knight
#### Documentation
- logbook update for local playlists batch - (9f25ae6) - White Knight

- - -

## v0.3.0 - 2026-11-06
#### Features
- (**playlists**) server playlists + progress bar with seek - (de89955) - White Knight
- (**ui**) global dark theme + sized cover art requests - (66bdebb) - White Knight
#### Bug Fixes
- (**album**) guard missing songs array from server variants; add AGENTS.md - (3c31c3d) - White Knight
- (**navidrome**) wire keys leaked into the IPC direction; null titles - (b4f0409) - White Knight

- - -

## v0.2.1 - 2026-11-06
#### Bug Fixes
- (**player**) next/prev keep the playback mode and artist - (573fa2d) - White Knight

- - -

## v0.2.0 - 2026-11-06
#### Features
- (**codecs**) widen engine coverage to symphonia's decoder set - (0fa15fc) - White Knight

- - -

## v0.1.1 - 2026-11-06
#### Bug Fixes
- (**playback**) rodio 0.21 Sink::clear() leaves the sink PAUSED - (41d7ac5) - White Knight
#### Continuous Integration
- sanity gate also checks cargo, prints apt install line - (539281f) - White Knight
- pin Node 22 for Angular CLI via setup-node (runner has v20) - (646cb51) - White Knight

- - -

Changelog generated by [cocogitto](https://github.com/cocogitto/cocogitto).
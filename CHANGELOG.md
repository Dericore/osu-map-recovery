# Changelog

## 0.2.5

- Replace the sample collection preview with a working builder using the loaded profile's per-difficulty metadata and public play counts.
- Support frequently played, top N, verified recoveries from the current session, all played maps and hand-picked collections, with game-mode filtering.
- Identify matching local difficulties by full-file MD5 from stable maps, downloaded archives and lazer's file store. Missing maps are explicit and block saving until deselected or downloaded.
- Save compatible `collection.db` files; merge existing collections by name with a byte-for-byte backup and atomic replacement.
- Export lazer import ZIPs containing the collection database, import marker and instructions, without editing Realm.
- Remove bundled personal demo data. Older saved lists remain readable and require a rebuild for collections.
- Add format, merge/backup, missing-map, cancellation, history deduplication and lazer-package regression tests.

## 0.2.0

- Overall progress across concurrent downloads, with downloaded, verified and skipped counts.
- Persistent Complete — 100% state after verification, plus separate paused, cancelled and failed states.
- Full-width progress bar and reorganized queue controls.
- Collections design preview: frequently played, top N, recovered sample session, all played maps and hand-picked selections, with a game-mode filter and review step.
- Regression tests for aggregate progress, unknown sizes, retries, skipped maps, cancellation and completion ordering.
- Versioned release packaging with portable executable, source archive and SHA-256 checksums.

The collections window uses bundled sample history from Mezo-. It demonstrates the interface only: collection export/import and live profile integration are not implemented.

## 0.1.0

First public release of osu! Map Recovery, a portable Windows app for rebuilding a lost beatmap library from public play history.

- Public history collection for stable/lazer views and all four modes.
- Local map comparison, review and explicit download confirmation.
- Sortable recovery list, size lookup, and configurable parallel downloads.
- Download-then-verify passes with deferred retries.
- Pause, cancel, skip, and reuse of completed staged transfers.
- Stable/folder destinations and explicit lazer import from staging.
- Embedded multi-resolution application icon.

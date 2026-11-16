# Changelog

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

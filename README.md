# osu! Map Recovery

<img src="assets/app-icon.png" width="96" alt="osu! Map Recovery icon">

**Formatted your PC? Lost your maps? Rebuild your osu! library from your play history.**

osu! Map Recovery turns your public osu! play history into a recovery list, compares it with the maps you still have, and downloads the missing mapsets. Choose a folder, your stable Songs folder, or lazer staging, review the list, then press Download.

[Download the latest portable release](https://github.com/Dericore/osu-map-recovery/releases/latest) · [Report a problem](https://github.com/Dericore/osu-map-recovery/issues)

This is recovery from public records: offline or unsubmitted plays, maps without a public record, and unavailable mirror files may be missing. It recovers map archives; scores, settings, original collections and skins are not restored. You can create new collections from the recovered history. It is an independent community tool, unaffiliated with osu!.

## Features

- Recover played mapsets across stable and lazer public history, across all four game modes.
- Compare against existing archives and installed maps to download missing difficulties.
- Sort by mapset ID, artist/title, or archive size; filter the recovery list.
- Five parallel downloads by default, configurable without an artificial cap.
- 5-mirror failover cascade with automatic multipart unwrapping, stall timeouts, and legacy pre-2013 `.osu` verification.
- Optional `osu_session` cookie fallback (with instant skip for previously logged 404 mapsets) to recover unmirrored official beatmaps.
- Finish each download pass before verification; retry failures at the end.
- Pause, cancel or skip maps before starting and while the queue runs.
- Overall queue progress with download/verification counts and a clear completion state.
- Create collections from your profile with five collection types, a game-mode filter, stable database merging and lazer import packages.
- Portable native Windows app written in Rust, with an embedded application icon.

## Download

Open [Releases](https://github.com/Dericore/osu-map-recovery/releases/latest), download `osu-map-downloader-portable.zip`, extract it, and run `osu-map-downloader.exe`.

A portable Windows x64 application written in Rust with native Windows controls. No installer, Python, browser runtime, osu! API key, login or administrator access is required.

The portable executable includes its own pink download icon for Explorer, the title bar and taskbar. Standalone PNG and multi-resolution ICO files are included in the package; no separate icon file is needed to run the app.

## Use

1. Run `osu-map-downloader.exe`.
2. Enter an osu! profile URL, user ID or username and choose **Build list**.
3. Choose **Choose folder**, **osu!stable**, or **osu!lazer**. Check the displayed path, or select **Browse**.
4. Choose **Compare library**. Already-present maps are excluded; partially present mapsets stay eligible if a played difficulty is missing.
5. Review the list. Click **Mapset ID**, **Artist / title**, or **Size** to sort ascending; click again for descending. The selected sort order also orders the download queue. **Get sizes** queries the mirror without downloading archives; unsupported or unavailable sizes stay unknown and sort last.
6. Set **Parallel downloads**. The default is **5**, with no application-imposed upper cap. Only as many tasks as remaining maps are created. You can change it during a run: increasing starts additional tasks; decreasing lets current tasks finish before starting fewer.
7. *(Optional)* Paste your `osu_session` cookie into **osu! session** to recover unmirrored `404` beatmaps directly from official servers. In your browser on `osu.ppy.sh`, press **F12** → **Application** (or **Storage**) → **Cookies** → `https://ppy.sh`, and copy the raw `osu_session` value (without `osu_session=` or `;`). The token is saved locally so you only paste it once, and previously logged `404` mapsets skip the 5 mirrors on future runs.
8. Press **Download** explicitly to start.

The app downloads the entire selected queue, then verifies its completed archives. Failed transfers or verification failures are deferred until the end, with up to two retry passes using the available mirrors. Each retry pass also finishes its downloads before verification. Errors and official map links are recorded in `<destination>/.osu-map-downloader/downloads.jsonl`.

## Queue controls

The full-width overall progress bar tracks the selected queue across concurrent downloads, with downloaded, verified and skipped counts. Each mapset has equal weight; active downloads contribute their received fraction when the server provides a size. Unknown-size downloads advance when their transfer finishes. Progress stays below 100% until verification and retries finish. A failed map's retry can reduce the percentage because that map needs downloading again. Completion, skipped maps, remaining failures and cancellation are labelled separately; verified files are kept.

- **Pause queue / Resume queue:** works before starting and during downloads or verification. Paused network jobs retain their connection when possible; a connection timeout is deferred for retry.
- **Skip selected:** excludes highlighted rows before starting, or stops those particular mapsets while the queue runs. Multiple rows can be selected with Ctrl/Shift.
- **Include selected:** restores excluded rows during review. Existing files remain excluded.
- **Skip active:** skips all transfers or verification tasks currently active. Use **Skip selected** for just one map.
- **Cancel:** clears the proposed queue during review, or stops the active operation. Verified `.osz` files stay in place. Completely transferred files waiting for verification remain in the app's staging subfolder and are reused next run; unfinished active partial files are removed.
- **Select missing:** prepares all missing files again after cancelling or skipping.
- **Skip all:** marks all missing rows as skipped so you can filter and re-include specific maps.

Changing profile or destination invalidates confirmation: rebuild for a different profile, and compare the new location before downloading. Closing an active window requests cancellation and waits for cleanup.

## Collections

1. **Build list** for your profile. Lists saved by v0.2.0 or earlier must be rebuilt once to obtain per-difficulty metadata and play counts.
2. Download your missing maps or choose the folder containing your existing stable/lazer library, then press **Collections**. Preparation runs in the background and can be cancelled from the main window.
3. Choose **Frequently played** (at least N recorded plays per difficulty), **Most played (top N)**, **Recovered this session**, **All played maps**, or **Hand-picked**. Filter by game mode, edit the name and select individual difficulties. Unknown play counts are shown as unknown and excluded from count-based presets.
4. The **Local files** column identifies available difficulties. Download missing maps first, untick them, or use **Select available**. A collection cannot be saved while any selected map is unavailable. Hashes are computed from the complete local `.osu` files, including those inside downloaded `.osz` archives and lazer's file store.
5. Choose **Review collection**, then **Save collection…** for stable or **Export for lazer…**.

**stable:** close osu!, then save to its `collection.db` beside `osu!.exe` (not inside Songs), or export to another folder. Selecting an existing database merges the selection into a same-name collection or adds a new one; unrelated collections are preserved. Every update makes a byte-for-byte `collection.db.backup-*.db` backup before an atomic replacement. Malformed files are rejected without replacing them. Keep the backup until you have checked the collection in-game. Import downloaded map archives into stable as usual.

**lazer:** export a ZIP, extract it, then open **Settings → Run setup wizard → Import** in desktop lazer. Select the extracted folder as the previous osu! installation, check **Collections**, uncheck Beatmaps/Scores/Skins, and import. The package contains `collection.db`, `osu!.import.cfg` and instructions. Lazer combines same-name collections through its own importer; the app never edits Realm. The maps must also be imported to appear in song select. Existing export ZIPs are not overwritten.

**Recovered this session** includes played difficulties from mapsets downloaded and verified since loading this profile and destination in the current app session. Changing profile/destination or restarting clears that session history. Collections use the loaded public-history snapshot; this creates new collections and cannot recover your former collection names or memberships.

Format compatibility follows osu!'s [collection.db documentation](https://github.com/ppy/osu/wiki/Legacy-database-file-structure#collectiondb), [lazer collection importer](https://github.com/ppy/osu/blob/master/osu.Game/Database/LegacyCollectionImporter.cs) and [stable-import folder checks](https://github.com/ppy/osu/blob/master/osu.Game/Database/LegacyImportManager.cs). End-to-end in-game display depends on the matching maps being installed.

## stable and lazer

**stable:** the app checks common installation locations, protocol registration, and a configured `BeatmapDirectory` when found. Select the actual **Songs** folder if detection is wrong. Downloads are saved as `.osz` archives there; open/refresh stable or import the archives normally.

**lazer:** the app uses `%APPDATA%/osu`, including a custom `storage.ini` path if configured. Select the data folder containing `files` and `client.realm`. The app reads map headers from lazer's files to compare difficulty IDs. It never opens or edits the Realm database, and file presence does not guarantee that lazer currently lists the map (for example, deleted files awaiting cleanup).

lazer downloads are staged under `<lazer data folder>/Map Downloader`. This is an app-created staging folder, not an automatically watched import folder. Press **Import in lazer** to pass downloaded archives to lazer's normal import flow. If its executable is installed somewhere unexpected, **Open folder** and drag the `.osz` files into the running client. The same archives can be imported into stable as well.

## Coverage and storage

The collector reads every public most-played page, plus available best, first-place, pinned and recent score views for both legacy settings across all four modes. Public history cannot prove every offline or unsubmitted play. One download is one complete mapset, so it may contain additional difficulties you never played.

Downloads cascade across 5 mirrors (`mirror.hinamizawa.ai`, `catboy.best`, `osu.direct`, `nerinyan.moe`, and `nekoha.moe`) with automatic HTTP multipart `.osz` unwrapping, per-chunk stall timeouts, instant mirror rotation on rate limits, and legacy pre-2013 `.osu` verification support, and optional `osu_session` cookie fallback (with instant skip for previously logged 404 mapsets) for unmirrored official beatmaps. Files can be missing, restricted or out of date. No account passwords are read or sent; if you optionally provide an `osu_session` cookie, it is saved locally in `C:UsersdericAppDataLocal/OsuMapDownloader/session.txt` and sent only to `osu.ppy.sh` for unmirrored fallback downloads. Archives are streamed to disk, checked for matching map/difficulty IDs and ZIP CRC validity, and then renamed into the destination without replacing an existing user file. Archives larger than 2 GiB or expanding beyond 4 GiB are rejected.

The latest generated inventory is saved under `%LOCALAPPDATA%/OsuMapDownloader/inventory.json`. The application executable is portable; its small cached inventory follows the Windows user account. No registry values, file associations or game configuration are modified. Only an explicitly selected collection database is updated when you confirm a collection save; lazer's database is never edited directly.

## Build from source

Rust 2024 edition. On Windows with Visual Studio C++ Build Tools and the Windows SDK, run from a Developer PowerShell so `rc.exe` is on PATH:

```powershell
cargo test --locked
cargo build --release --locked
```

On Windows with the GNU Rust toolchain and MinGW (`gcc` and `windres` on PATH):

```powershell
cargo +stable-x86_64-pc-windows-gnu test --locked
cargo +stable-x86_64-pc-windows-gnu build --release --locked
```

The executable is produced at `target/release/osu-map-downloader.exe`. It depends on Windows system DLLs only. `Cargo.lock` pins dependencies; third-party notices are included.

## Verification

Release maintainers can run `python scripts/package-release.py --exe <built-exe> --output <release-directory>` with Python 3.11 or newer from a clean, committed checkout. Use an executable built from that exact commit. The script creates a new version directory with a portable ZIP, a source ZIP, the executable, the source commit and SHA-256 checksums. It refuses to overwrite an existing version directory.

Automated tests cover metadata parsing, incomplete mapsets, extensionless lazer files, invalid archives, pause/resume across parallel tasks, cancellation and skip while streaming, uncapped concurrency values, numeric/text/size sorting, staged-file reuse, concurrent requests, verification ordering, and retries deferred to the end. Collection tests cover history deduplication, filters, full-file hashes, database encoding, merging and backups, unavailable maps, cancellation and lazer export packages. A local HTTP fixture deliberately fails a map before succeeding on retry.

The real Windows UI is also checked separately using a small map inventory before release. Tests do not install maps into your game.

## Sources

- [osu! API documentation](https://osu.ppy.sh/docs/)
- [osu! public profile endpoints](https://github.com/ppy/osu-web/blob/master/app/Http/Controllers/UsersController.php)
- [lazer storage configuration](https://github.com/ppy/osu/blob/master/osu.Game/Configuration/StorageConfigManager.cs)
- [lazer startup/import handling](https://github.com/ppy/osu/blob/master/osu.Game/OsuGame.cs)
- [hinai download service](https://mirror.hinamizawa.ai/docs/beatmap-download)

## Contributing and license

Contributions and bug reports are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for development and verification steps.

The application source is available under the [MIT license](LICENSE). Dependency licenses are collected in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). Icon provenance is recorded in [assets/PROVENANCE.md](assets/PROVENANCE.md).

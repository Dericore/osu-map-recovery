# Contributing

Open an issue describing the problem or proposed improvement before substantial changes. For a bug, include the app version, Windows version, destination type, and steps to reproduce. Remove private paths or data from logs before attaching them.

## Development

Use Windows, current stable Rust, and either the Visual Studio C++ Build Tools with the Windows SDK or MinGW with the GNU Rust toolchain. See the README for build commands. Run these checks before submitting a pull request:

```powershell
cargo fmt --check
cargo test --locked
cargo build --release --locked
```

For GNU builds, add `+stable-x86_64-pc-windows-gnu` after `cargo`. Test download behavior in a temporary folder with a small list. Keep explicit download confirmation, responsive cancellation, archive validation and protection against overwriting existing files.

Never commit credentials, game databases, downloaded beatmaps, or private play-history exports. Match the native Windows interface and document behavior changes in the README. Contributions are submitted under the project's MIT license.

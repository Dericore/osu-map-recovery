"""Package a clean, committed checkout without replacing older release artifacts."""

import argparse
import hashlib
import shutil
import subprocess
import tomllib
import zipfile
from pathlib import Path


def main():
    repo = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=repo / "target/release/osu-map-downloader.exe")
    parser.add_argument("--output", type=Path, default=repo / "dist")
    args = parser.parse_args()

    def git(*arguments):
        return subprocess.check_output(["git", *arguments], cwd=repo, text=True).strip()

    if git("status", "--porcelain"):
        raise SystemExit("Commit the source changes before packaging a release.")
    exe = args.exe.resolve()
    if not exe.is_file() or exe.read_bytes()[:2] != b"MZ":
        raise SystemExit(f"Not a Windows executable: {exe}")
    version = tomllib.loads((repo / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    commit = git("rev-parse", "HEAD")
    output = args.output.resolve() / f"v{version}"
    # Deliberately fail if this version was already packaged. Never overwrite it.
    output.mkdir(parents=True, exist_ok=False)
    binary = output / "osu-map-downloader.exe"
    shutil.copy2(exe, binary)
    source_commit = output / "SOURCE_COMMIT.txt"
    source_commit.write_text(f"v{version}\n{commit}\n", encoding="utf-8")
    portable = output / "osu-map-downloader-portable.zip"
    with zipfile.ZipFile(portable, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        archive.write(binary, "osu-map-recovery/osu-map-downloader.exe")
        archive.write(source_commit, "osu-map-recovery/SOURCE_COMMIT.txt")
        for name in ["README.md", "LICENSE", "THIRD-PARTY-NOTICES.txt", "CHANGELOG.md", "CONTRIBUTING.md"]:
            archive.write(repo / name, f"osu-map-recovery/{name}")
        for name in ["app.ico", "app-icon.png"]:
            archive.write(repo / "assets" / name, f"osu-map-recovery/{name}")
    source = output / "osu-map-downloader-rust-source.zip"
    subprocess.run(["git", "archive", "--format=zip", "--prefix=osu-map-recovery/", "-o", str(source), commit], cwd=repo, check=True)
    for path in [portable, source]:
        with zipfile.ZipFile(path) as archive:
            if archive.testzip() is not None:
                raise SystemExit(f"Archive validation failed: {path}")
    checksums = "".join(
        f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n"
        for path in [binary, portable, source, source_commit]
    )
    (output / "SHA256.txt").write_text(checksums, encoding="utf-8")
    print(f"Packaged v{version} from {commit}\n{output}\n{checksums}")


if __name__ == "__main__":
    main()

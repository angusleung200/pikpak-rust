#!/usr/bin/env python3
"""Stage one pinned official PikPak CLI in a desktop package, never on PATH."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

LOCK = json.loads(Path(__file__).with_name("pikpak-cli.json").read_text(encoding="utf-8"))
VERSION = LOCK["version"]
BASE = f"https://download.mypikpak.com/cli/release/v{VERSION}"
SYSTEMS = {"linux": "linux", "macos": "darwin", "windows": "windows"}
CPUS = {"x86_64": "amd64", "amd64": "amd64", "aarch64": "arm64", "arm64": "arm64"}


def asset_name(system, arch):
    suffix = ".exe" if system == "windows" else ""
    return f"pikpak_{SYSTEMS[system]}_{CPUS[arch]}{suffix}"


def stage(system, arch, root, source_dir=None):
    name = asset_name(system, arch)
    expected = LOCK["sha256"][name]
    if system == "macos":
        binary = root / "Helpers/pikpak"
        notices = root / "Resources"
    else:
        binary = root / "runtime/bin" / ("pikpak.exe" if system == "windows" else "pikpak")
        notices = root / "runtime/licenses"

    binary.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=binary.parent) as temp:
        candidate = Path(temp) / name
        if source_dir:
            shutil.copyfile(Path(source_dir) / name, candidate)
        else:
            subprocess.run([
                "curl", "-q", "--fail", "--silent", "--show-error", "--location",
                "--proto", "=https", "--proto-redir", "=https", "--retry", "3",
                "--connect-timeout", "20", "--max-time", "180",
                "--output", str(candidate), f"{BASE}/{name}",
            ], check=True)
        digest = hashlib.sha256()
        with candidate.open("rb") as stream:
            for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                digest.update(chunk)
        if digest.hexdigest() != expected:
            raise RuntimeError(f"SHA-256 mismatch for {name} v{VERSION}")
        candidate.chmod(0o755)
        candidate.replace(binary)

    notices.mkdir(parents=True, exist_ok=True)
    (notices / "PIKPAK-CLI.txt").write_text(
        f"PikPak CLI v{VERSION} by PikCloud Pte. Ltd.\n"
        "This third-party executable is separate from the MIT-licensed PikPak Rust code.\n"
        "https://mypikpak.com/en-US/cli\n"
        "https://mypikpak.com/en-US/policy/user-agreement\n\n"
        f"Original download: {BASE}/{name}\n"
        f"Original SHA-256: {expected}\n",
        encoding="utf-8",
    )
    print(f"Bundled verified PikPak CLI v{VERSION} ({name})")
    return binary


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", choices=SYSTEMS)
    parser.add_argument("arch", choices=CPUS)
    parser.add_argument("root", type=Path, help="Application directory, or Contents on macOS")
    args = parser.parse_args()
    stage(args.system, args.arch, args.root, os.environ.get("PIKPAK_CLI_SOURCE_DIR"))

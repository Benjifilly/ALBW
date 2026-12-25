"""Build the portable Windows release archive from a clean release binary."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
ASSET = "ALBW-Windows-x64.zip"
TEST_ASSET = "ALBW-Internet-test-Windows-x64.zip"
WORKER = "ALBW-Online.exe"
SDK = "EOSSDK-Win64-Shipping.dll"
OVERRIDES = "coop enemy hooks item life prog wall world".split()


def notices() -> str:
    """Collect attribution and license texts shipped in the Cargo registry."""
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1",
        "--filter-platform", "x86_64-pc-windows-gnu",
    ], cwd=ROOT))
    packages = sorted((p for p in metadata["packages"] if p["source"]), key=lambda p: p["name"])
    lines = ["ALBW dependency notices", "",
             "Dependency sources and exact versions are listed below. This inventory",
             "also includes build tools. MPL-licensed dependencies are unmodified.",
             "Source archives: https://crates.io/api/v1/crates/<name>/<version>/download", ""]
    texts: dict[str, int] = {}
    for package in packages:
        folder = Path(package["manifest_path"]).parent
        files = [p for p in folder.iterdir() if p.name.lower().startswith(("licen", "copying", "notice", "copyright"))]
        if package["name"] == "epaint_default_fonts":
            files.extend((folder / "fonts").glob("*.txt"))
        refs = []
        for path in sorted(files):
            if path.is_file():
                text = path.read_text("utf-8", errors="replace").strip()
                refs.append(str(texts.setdefault(text, len(texts) + 1)))
        name, version = package["name"], package["version"]
        lines.append(f"{name} {version} | {package['license']} | https://crates.io/crates/{name}/{version}")
        if refs:
            lines.append("    License texts " + ", ".join(refs))
    for text, number in texts.items():
        lines.append(f"\n--- {number} ---\n{text}")
    return "\n".join(lines) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--internet-test", type=Path, help="directory with the verified player worker and SDK")
    parser.add_argument("--output-dir", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    online = args.internet_test
    if online:
        online = online.resolve()
        if not (online / SDK).is_file() or not (online / WORKER).is_file():
            raise SystemExit("Incomplete Internet module")
        if "eos-dev.dat".encode("utf-16le") in (online / WORKER).read_bytes():
            raise SystemExit("Developer probe cannot be packaged")
        subprocess.run([online / WORKER, "--check-player"], cwd=online, timeout=15, check=True)
    asset = TEST_ASSET if online else ASSET
    version = re.search(r'APP_VERSION: &str = "([0-9.]+)"', (ROOT / "crates/zakuro/src/theme.rs").read_text("utf-8"))[1]
    result = args.output_dir.resolve() / asset
    result.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=result.parent) as work:
        exe = Path(work) / "ALBW.exe"
        subprocess.run(["strip", "--strip-debug", "-o", exe, ROOT / "target/portable/release/zakuro.exe"], check=True)
        data = exe.read_bytes()
        if b"\\Users\\" in data or b"/Users/" in data:
            raise RuntimeError("Personal build paths detected. Build with path remapping.")
        staged = Path(work) / asset
        with zipfile.ZipFile(staged, "w", zipfile.ZIP_DEFLATED, compresslevel=7) as package:
            package.write(exe, "ALBW.exe")
            package.writestr("ALBW.portable", "ALBW portable Windows installation\n")
            package.writestr("THIRD-PARTY.txt", notices())
            package.writestr("README.txt", (
                f"ALBW {version} for Windows x64\r\n"
                + ("Private Internet test. Keep the online folder beside ALBW.exe. Read INTERNET.txt.\r\n" if online else "")
                + "\r\n"
                "Extract the full folder, then launch ALBW.exe. Keep overrides beside it.\r\n"
                "Choose Play, select your own decrypted EUR game and click Recompile.\r\n"
                "Use Settings > General > Interface language to change menus and notifications.\r\n"
                "Console language controls the game separately.\r\n"
                "Use the same client version on all PCs. Back up your user folder first.\r\n"
                "Multiplayer > Adventure > Choose: create an adventure or import a copy.\r\n"
                "Save at a weather vane. F5 and F8 are available only in solo play.\r\n"
                + ("" if online else "This package includes solo and LAN play. The Internet module is separate.\r\n")
                + "Automatic updates can be disabled in Settings > General.\r\n"
                "https://github.com/Benjifilly/ALBW\r\n"
            ))
            if online:
                for name in (WORKER, SDK):
                    package.write(online / name, "online/" + name)
                package.write(ROOT / "scripts/eos/INTERNET.txt", "INTERNET.txt")
            package.write(ROOT / "LICENSE", "LICENSE")
            package.write(ROOT / "NOTICE.md", "NOTICE.md")
            package.write(ROOT / "crates/zakuro/assets/Cinzel-OFL.txt", "Cinzel-OFL.txt")
            for name in ["albw_eur.h"] + [f"albw_{item}.c" for item in OVERRIDES]:
                package.write(ROOT / "overrides" / name, "overrides/" + name)
        with zipfile.ZipFile(staged) as check:
            if check.testzip() is not None:
                raise RuntimeError("ZIP verification failed")
        staged.replace(result)
    checksum = hashlib.sha256(result.read_bytes()).hexdigest()
    result.with_suffix(".zip.sha256").write_text(f"{checksum}  {asset}\n", encoding="ascii")
    print(f"ALBW v{version} | {result.name} | SHA-256 {checksum}")


if __name__ == "__main__":
    main()

"""Build the portable Windows release archive from a clean release binary."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
ASSET = "ALBW-Windows-x64.zip"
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
    version = re.search(r'APP_VERSION: &str = "([0-9.]+)"', (ROOT / "crates/zakuro/src/theme.rs").read_text("utf-8"))[1]
    result = ROOT / "dist" / ASSET
    result.parent.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        exe = Path(work) / "ALBW.exe"
        subprocess.run(["strip", "--strip-debug", "-o", exe, ROOT / "target/portable/release/zakuro.exe"], check=True)
        data = exe.read_bytes()
        if b"\\Users\\" in data or b"/Users/" in data:
            raise RuntimeError("Personal build paths detected. Build with path remapping.")
        with zipfile.ZipFile(result, "w", zipfile.ZIP_DEFLATED, compresslevel=7) as package:
            package.write(exe, "ALBW.exe")
            package.writestr("ALBW.portable", "ALBW portable Windows installation\n")
            package.writestr("THIRD-PARTY.txt", notices())
            package.writestr("README.txt", (
                f"ALBW {version} for Windows x64\r\n\r\n"
                "Extract the full folder, then launch ALBW.exe. Keep overrides beside it.\r\n"
                "Choose Play, select your own decrypted EUR game and click Recompile.\r\n"
                "Use Settings > General > Interface language to change menus and notifications.\r\n"
                "Console language controls the game separately.\r\n"
                "Automatic updates can be disabled in Settings > General.\r\n"
                "https://github.com/Benjifilly/ALBW\r\n"
            ))
            package.write(ROOT / "LICENSE", "LICENSE")
            package.write(ROOT / "NOTICE.md", "NOTICE.md")
            package.write(ROOT / "crates/zakuro/assets/Cinzel-OFL.txt", "Cinzel-OFL.txt")
            for name in ["albw_eur.h"] + [f"albw_{item}.c" for item in OVERRIDES]:
                package.write(ROOT / "overrides" / name, "overrides/" + name)
    checksum = hashlib.sha256(result.read_bytes()).hexdigest()
    result.with_suffix(".zip.sha256").write_text(f"{checksum}  {ASSET}\n", encoding="ascii")
    print(f"ALBW v{version} | {result.name} | SHA-256 {checksum}")


if __name__ == "__main__":
    main()

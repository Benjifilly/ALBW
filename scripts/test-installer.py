"""Exercise the actual portable installer in disposable folders on Windows."""
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = (ROOT / "scripts/install-update.ps1").read_text("utf-8")
FILES = ["LICENSE", "NOTICE.md", "Cinzel-OFL.txt", "THIRD-PARTY.txt", "README.txt"]
FILES += [f"overrides/{p.name}" for p in (ROOT / "overrides").iterdir() if p.suffix in {".c", ".h"}]
FILES.append("ALBW.exe")


def check(root: Path, case: str) -> None:
    folder = root / case
    (folder / "overrides").mkdir(parents=True)
    (folder / "ALBW.portable").write_text("portable")
    (folder / "user").mkdir()
    settings = folder / "user/settings.toml"
    settings.write_text("preserve")
    if case == "checkout":
        (folder / ".git").mkdir()
    for name in FILES:
        (folder / name).write_text("original")
    archive = folder / ".albw-update.zip"
    with zipfile.ZipFile(archive, "w") as package:
        for name in FILES:
            if case == "incomplete" and name == "ALBW.exe":
                continue
            package.writestr(name, "updated")
        package.writestr("../forbidden", "denied")
        package.writestr("user/settings.toml", "denied")
    digest = hashlib.sha256(archive.read_bytes()).hexdigest() if case != "bad-sha" else "0" * 64
    env = dict(os.environ, ALBW_INSTALL_ROOT=str(folder), ALBW_PARENT_PID="2147000000", ALBW_INSTALL_SHA=digest)
    cmd = ["powershell.exe", "-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", SCRIPT]
    locked = (folder / "ALBW.exe").open("rb") if case == "rollback" else None
    try:
        result = subprocess.run(cmd, cwd=folder, env=env, timeout=30, creationflags=subprocess.CREATE_NO_WINDOW)
    finally:
        if locked:
            locked.close()
    assert (case == "success") == (result.returncode == 0), case
    expected = "updated" if case == "success" else "original"
    assert all((folder / name).read_text() == expected for name in FILES), case
    assert settings.read_text() == "preserve" and not (root / "forbidden").exists()
    print(case, "passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        for test in ("success", "bad-sha", "incomplete", "checkout", "rollback"):
            check(Path(work), test)

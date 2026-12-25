"""Exercise the actual portable installer and public ZIP allowlist in disposable folders."""
import hashlib
import importlib.util
import os
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = (ROOT / "scripts/install-update.ps1").read_text("utf-8")
FILES = ["LICENSE", "NOTICE.md", "Cinzel-OFL.txt", "THIRD-PARTY.txt", "README.txt"]
FILES += [f"overrides/{p.name}" for p in sorted((ROOT / "overrides").iterdir()) if p.suffix in {".c", ".h"}]
FILES.append("ALBW.exe")


def load_packager():
    spec = importlib.util.spec_from_file_location("package_windows", ROOT / "scripts/package-windows.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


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
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as package:
        for name in FILES:
            if case == "incomplete" and name == "ALBW.exe":
                continue
            if case == "oversized-entry" and name == "README.txt":
                package.writestr(name, b"A" * (16 * 1024 * 1024 + 1))
                continue
            package.writestr(name, "updated")
            if case == "duplicate-entry" and name == "ALBW.exe":
                package.writestr(name, "duplicate")
        package.writestr("../forbidden", "denied")
        package.writestr("user/settings.toml", "denied")
        package.writestr("online/ALBW-Online.exe", "denied")
        package.writestr("online/EOSSDK-Win64-Shipping.dll", "denied")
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
    assert settings.read_text() == "preserve"
    assert not (root / "forbidden").exists()
    assert not (folder / "online").exists()
    print(case, "passed")


def check_public_zip_allowlist(root: Path) -> None:
    pkg = load_packager()
    ps_entries = set(re.findall(r"'([^']+)'", re.search(r"\$files = @\((.*?)\)", SCRIPT, re.S)[1]))
    assert ps_entries == set(FILES), (ps_entries, set(FILES))
    assert pkg.expected_entries(online=False) == set(FILES) | {"ALBW.portable"}

    def write_zip(path: Path, entries: dict[str, bytes]) -> None:
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as zf:
            for name, payload in entries.items():
                zf.writestr(name, payload)

    base_public = {name: b"ok" for name in pkg.expected_entries(online=False)}
    good_public = root / "ALBW-Windows-x64.zip"
    write_zip(good_public, base_public)
    pkg.verify_archive_contents(good_public, online=False)

    forbidden_extras = [
        ("online/ALBW-Online.exe", b"worker"),
        ("online/EOSSDK-Win64-Shipping.dll", b"sdk"),
        ("INTERNET.txt", b"private"),
        ("eos-player.dat", b"profile"),
        ("eos-dev.dat", b"dev"),
        ("user/settings.toml", b"personal"),
        ("user/savedata/00040000000EC400/Save_0.bin", b"save"),
        ("../escape.txt", b"escape"),
    ]
    for idx, (bad_name, bad_bytes) in enumerate(forbidden_extras):
        bad_zip = root / f"bad_public_{idx}.zip"
        entries = dict(base_public)
        entries[bad_name] = bad_bytes
        write_zip(bad_zip, entries)
        try:
            pkg.verify_archive_contents(bad_zip, online=False)
        except RuntimeError:
            pass
        else:
            raise AssertionError(f"Public ZIP validator accepted forbidden entry {bad_name}")

    leaked_path_zip = root / "leaked_path.zip"
    leaked = dict(base_public)
    leaked["README.txt"] = b"C:\\Users\\alice\\ALBW"
    write_zip(leaked_path_zip, leaked)
    try:
        pkg.verify_archive_contents(leaked_path_zip, online=False)
    except RuntimeError:
        pass
    else:
        raise AssertionError("Public ZIP validator accepted personal path in README.txt")

    base_private = {name: b"ok" for name in pkg.expected_entries(online=True)}
    good_private = root / "ALBW-Internet-test-Windows-x64.zip"
    write_zip(good_private, base_private)
    pkg.verify_archive_contents(good_private, online=True)
    try:
        pkg.verify_archive_contents(good_private, online=False)
    except RuntimeError:
        pass
    else:
        raise AssertionError("Public ZIP validator accepted private Internet ZIP")

    dev_private = root / "dev_private.zip"
    dev_entries = dict(base_private)
    dev_entries["online/ALBW-Online.exe"] = "eos-dev.dat".encode("utf-16le")
    write_zip(dev_private, dev_entries)
    try:
        pkg.verify_archive_contents(dev_private, online=True)
    except RuntimeError:
        pass
    else:
        raise AssertionError("Private ZIP validator accepted dev EOS probe")

    print("public-zip-allowlist passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        work_path = Path(work)
        for test in ("success", "bad-sha", "incomplete", "checkout", "rollback", "duplicate-entry", "oversized-entry"):
            check(work_path, test)
        check_public_zip_allowlist(work_path)

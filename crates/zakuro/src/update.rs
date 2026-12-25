//! Windows portable releases only. Never update a checkout or load arbitrary
//! download URLs. GitHub's release metadata supplies the size and SHA-256.
use std::{path::{Path, PathBuf}, process::Command, sync::mpsc};
use serde::Deserialize;
use sha2::{Digest, Sha256};

const API: &str = "https://api.github.com/repos/Benjifilly/ALBW/releases/latest";
const DOWNLOAD: &str = "https://github.com/Benjifilly/ALBW/releases/download";
const FILE: &str = "ALBW-Windows-x64.zip";
const LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

fn version(text: &str) -> Option<[u32; 3]> {
    let parts: Vec<_> = text.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|s| s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit())) {
        return None;
    }
    Some([parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?])
}

impl Release {
    fn candidate(&self, current: &str) -> Result<Option<(&Asset, &str)>, String> {
        if self.draft || self.prerelease {
            return Ok(None);
        }
        let newest = self.tag_name.strip_prefix('v').and_then(version).ok_or("Unexpected release tag")?;
        if newest <= version(current).ok_or("Invalid installed version")? {
            return Ok(None);
        }
        let mut matches = self.assets.iter().filter(|a| a.name == FILE);
        let asset = matches.next().ok_or("Missing Windows package")?;
        if matches.next().is_some() {
            return Err("Duplicate Windows package asset".into());
        }
        let sha = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).ok_or("Missing package digest")?;
        if sha.len() != 64 || !sha.bytes().all(|c| c.is_ascii_hexdigit()) || !(1..=LIMIT).contains(&asset.size)
            || asset.browser_download_url != format!("{DOWNLOAD}/{}/{FILE}", self.tag_name) {
            return Err("Invalid Windows package metadata".into());
        }
        Ok(Some((asset, sha)))
    }
}

fn system_program(name: &str) -> Command {
    let windows = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let mut command = Command::new(windows.join("System32").join(name));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

fn curl(url: &str, seconds: &str, limit: u64) -> Command {
    let mut cmd = system_program("curl.exe");
    cmd.args(["-q", "--fail", "--silent", "--show-error", "--location", "--proto", "=https",
        "--proto-redir", "=https", "--max-redirs", "4", "--connect-timeout", "6",
        "--max-time", seconds, "--max-filesize", &limit.to_string(), "--user-agent", "ALBW-Updater", url]);
    cmd
}

fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

fn verify(path: &Path, size: u64, expected: &str) -> Result<(), String> {
    if is_symlink(path) {
        return Err("Refusing symlinked update archive".into());
    }
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let len = std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
    if len != size || !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(expected) {
        return Err("Downloaded package failed integrity check".into());
    }
    Ok(())
}

pub struct Pending {
    root: PathBuf,
    sha: String,
    tag: String,
}

fn check(root: PathBuf) -> Result<Option<Pending>, String> {
    let resp = curl(API, "15", 1024 * 1024).output().map_err(|e| e.to_string())?;
    if !resp.status.success() {
        return Err("GitHub is unavailable".into());
    }
    let release: Release = serde_json::from_slice(&resp.stdout).map_err(|e| e.to_string())?;
    let Some((asset, sha)) = release.candidate(crate::theme::APP_VERSION)? else { return Ok(None) };
    let path = root.join(".albw-update.zip");
    if is_symlink(&path) {
        return Err("Refusing symlinked update archive".into());
    }
    if verify(&path, asset.size, sha).is_err() {
        let partial = root.join(".albw-download.tmp");
        if is_symlink(&partial) {
            return Err("Refusing symlinked download file".into());
        }
        let file = std::fs::File::create_new(&partial).or_else(|_| {
            std::fs::remove_file(&partial)?;
            std::fs::File::create_new(&partial)
        }).map_err(|e| e.to_string())?;
        let result = curl(&asset.browser_download_url, "300", asset.size).stdout(file).status();
        if !result.is_ok_and(|s| s.success()) {
            let _ = std::fs::remove_file(&partial);
            return Err("Package download failed".into());
        }
        if let Err(err) = verify(&partial, asset.size, sha) {
            let _ = std::fs::remove_file(&partial);
            return Err(err);
        }
        if let Err(err) = std::fs::rename(&partial, &path) {
            let _ = std::fs::remove_file(&partial);
            return Err(err.to_string());
        }
    }
    Ok(Some(Pending { root, sha: sha.to_owned(), tag: release.tag_name }))
}

#[derive(Default)]
pub struct Updater {
    root: Option<PathBuf>,
    job: Option<mpsc::Receiver<Result<Option<Pending>, String>>>,
    pending: Option<Pending>,
    pub status: String,
}

impl Updater {
    pub fn init(&mut self, enabled: bool) {
        if !cfg!(all(windows, target_arch = "x86_64")) { return; }
        let Ok(exe) = std::env::current_exe() else { return };
        let Some(root) = exe.parent() else { return };
        if exe.file_name().and_then(|s| s.to_str()) != Some("ALBW.exe") || !root.join("ALBW.portable").is_file()
            || root.join(".git").exists() || root.join("Cargo.toml").exists() { return; }
        self.root = Some(root.to_owned());
        self.set_enabled(enabled);
    }

    pub fn portable_root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn refresh_language(&mut self) {
        if let Some(pending) = &self.pending {
            self.status = crate::i18n::tf("{} · ready on exit", &[&pending.tag]);
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        let Some(root) = self.root.clone() else { return };
        if !enabled {
            self.pending = None;
            self.status = "Off".into();
        } else if self.job.is_none() && self.pending.is_none() {
            let (send, receive) = mpsc::channel();
            self.job = Some(receive);
            self.status = "Checking GitHub…".into();
            std::thread::spawn(move || { let _ = send.send(check(root)); });
        } else if self.job.is_some() {
            self.status = "Checking GitHub…".into();
        }
    }

    pub fn poll(&mut self, enabled: bool) -> Option<String> {
        let result = match self.job.as_ref()?.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("Update worker stopped".into()),
        };
        self.job = None;
        if !enabled { return None; }
        match result {
            Ok(None) => self.status = "Up to date".into(),
            Ok(Some(pending)) => {
                self.status = crate::i18n::tf("{} · ready on exit", &[&pending.tag]);
                self.pending = Some(pending);
                return Some(crate::i18n::tf("ALBW {}. Close all windows to install.", &[&self.status]));
            }
            Err(reason) => {
                log::warn!("Update check: {reason}");
                self.status = "Check failed · retry next launch".into();
            }
        }
        None
    }

    pub fn install_on_exit(&mut self) {
        let Some(pending) = self.pending.take() else { return };
        let script = include_str!("../../../scripts/install-update.ps1");
        let result = system_program(r"WindowsPowerShell\v1.0\powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
            .env("ALBW_INSTALL_ROOT", &pending.root)
            .env("ALBW_INSTALL_SHA", &pending.sha)
            .env("ALBW_PARENT_PID", std::process::id().to_string())
            .current_dir(&pending.root).spawn();
        if let Err(e) = result { log::warn!("Update installation could not start: {e}"); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Release {
        Release { tag_name: "v0.10.0".into(), draft: false, prerelease: false, assets: vec![Asset {
            name: FILE.into(), size: 5, digest: Some(format!("sha256:{}", "a".repeat(64))),
            browser_download_url: format!("{DOWNLOAD}/v0.10.0/{FILE}"),
        }] }
    }

    #[test]
    fn only_a_newer_stable_release_from_this_repository_is_eligible() {
        let mut r = sample();
        assert!(r.candidate("0.9.9").unwrap().is_some());
        assert!(r.candidate("0.10.0").unwrap().is_none());
        assert!(r.candidate("1.0.0").unwrap().is_none());
        r.prerelease = true;
        assert!(r.candidate("0.2.0").unwrap().is_none());
        r.prerelease = false;
        r.assets[0].browser_download_url = "https://example.org/ALBW.exe".into();
        assert!(r.candidate("0.2.0").is_err());
        assert!(version("1.0.0-rc.2").is_none());
    }

    #[test]
    fn reject_missing_digest_or_corrupt_bytes() {
        let mut r = sample();
        r.assets[0].digest = None;
        assert!(r.candidate("0.2.0").is_err());
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let size = path.metadata().unwrap().len();
        let correct = format!("{:x}", Sha256::digest(std::fs::read(&path).unwrap()));
        assert!(verify(&path, size, &correct).is_ok());
        assert!(verify(&path, size + 1, &correct).is_err());
        assert!(verify(&path, size, &"0".repeat(64)).is_err());
    }

    #[test]
    fn reject_draft_duplicate_oversized_or_malformed_release_metadata() {
        let mut r = sample();
        r.draft = true;
        assert!(r.candidate("0.2.0").unwrap().is_none());

        let mut dup = sample();
        dup.assets.push(Asset {
            name: FILE.into(),
            size: 5,
            digest: Some(format!("sha256:{}", "b".repeat(64))),
            browser_download_url: format!("{DOWNLOAD}/v0.10.0/{FILE}"),
        });
        assert!(dup.candidate("0.2.0").is_err());

        let mut zero = sample();
        zero.assets[0].size = 0;
        assert!(zero.candidate("0.2.0").is_err());

        let mut huge = sample();
        huge.assets[0].size = LIMIT + 1;
        assert!(huge.candidate("0.2.0").is_err());

        let mut bad_hex = sample();
        bad_hex.assets[0].digest = Some(format!("sha256:{}", "z".repeat(64)));
        assert!(bad_hex.candidate("0.2.0").is_err());

        let mut wrong_tag_url = sample();
        wrong_tag_url.assets[0].browser_download_url = format!("{DOWNLOAD}/v0.9.9/{FILE}");
        assert!(wrong_tag_url.candidate("0.2.0").is_err());
    }
}

//! a game's texture packs: the folders in its mods' textures folder, in the
//! order and turned on or off as the settings keep them, what each holds,
//! and pictures of it to show; and the game file mods beside them.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use serde::{Deserialize, Serialize};
use zakuro_gpu::pack::Survey;

/// the name a pack laid straight in the textures folder goes by.
pub const ROOT_PACK: &str = ".";

/// a pack as the settings keep it, its folder's name and whether it draws.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackChoice {
    pub folder: String,
    pub enabled: bool,
}

/// a pack on disk, in its place in the order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub folder: String,
    pub path: PathBuf,
    pub enabled: bool,
}

/// whether the textures folder is one pack itself, with a pack.json or
/// pictures at its top, rather than packs in folders of their own.
fn single(textures: &Path) -> bool {
    textures.join("pack.json").is_file()
        || std::fs::read_dir(textures).is_ok_and(|entries| {
            entries.filter_map(Result::ok).any(|entry| entry.path().extension().is_some_and(|extension| extension.eq_ignore_ascii_case("png")))
        })
}

/// the packs in the textures folder, in the order the choices give, those
/// the choices don't know last and turned on.
pub fn find(textures: &Path, choices: &[PackChoice]) -> Vec<Found> {
    let mut on_disk: Vec<(String, PathBuf)> = if !textures.is_dir() {
        Vec::new()
    } else if single(textures) {
        vec![(ROOT_PACK.to_owned(), textures.to_path_buf())]
    } else {
        let mut folders: Vec<(String, PathBuf)> = std::fs::read_dir(textures)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|entry| entry.path().is_dir())
                    .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path()))
                    .collect()
            })
            .unwrap_or_default();
        folders.sort_by_key(|(name, _)| name.to_lowercase());
        folders
    };
    let mut found = Vec::new();
    for choice in choices {
        if let Some(at) = on_disk.iter().position(|(name, _)| *name == choice.folder) {
            let (folder, path) = on_disk.remove(at);
            found.push(Found { folder, path, enabled: choice.enabled });
        }
    }
    found.extend(on_disk.into_iter().map(|(folder, path)| Found { folder, path, enabled: true }));
    found
}

/// the choices the packs make, to keep.
pub fn choices(found: &[Found]) -> Vec<PackChoice> {
    found.iter().map(|pack| PackChoice { folder: pack.folder.clone(), enabled: pack.enabled }).collect()
}

/// the folders of the packs turned on, the first winning.
pub fn active(found: &[Found]) -> Vec<PathBuf> {
    found.iter().filter(|pack| pack.enabled).map(|pack| pack.path.clone()).collect()
}

/// what a pack holds, and some of its pictures made small.
pub struct Inspected {
    pub survey: Survey,
    pub thumbnails: Vec<egui::ColorImage>,
}

/// the side the pictures shown of a pack are made to.
pub const THUMBNAIL: u32 = 160;

/// looks at the pack in dir away from the interface.
pub fn inspect(dir: PathBuf) -> Receiver<Inspected> {
    let (send, receive) = channel();
    std::thread::spawn(move || {
        let survey = zakuro_gpu::pack::survey(&dir);
        let thumbnails = survey.samples.iter().take(4).filter_map(|path| thumbnail(path, survey.upright)).collect();
        let _ = send.send(Inspected { survey, thumbnails });
    });
    receive
}

/// a picture cut to a square in its middle and made THUMBNAIL wide.
fn thumbnail(path: &Path, upright: bool) -> Option<egui::ColorImage> {
    let picture = image::open(path).ok()?;
    let picture = if upright { picture } else { picture.flipv() };
    let picture = picture.resize_to_fill(THUMBNAIL, THUMBNAIL, image::imageops::FilterType::Triangle).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([picture.width() as usize, picture.height() as usize], picture.as_raw()))
}

/// how far copying a pack in has come.
pub enum Copying {
    Progress { done: usize, total: usize },
    Done(Result<String, String>),
}

/// copies the pack in from into a new folder of the textures folder, away
/// from the interface, saying how far it has come.
pub fn copy_in(from: PathBuf, textures: PathBuf) -> Receiver<Copying> {
    let (send, receive) = channel();
    std::thread::spawn(move || {
        let result = (|| {
            let name = from.file_name().map(|name| name.to_string_lossy().into_owned()).filter(|name| !name.is_empty()).ok_or("the folder has no name")?;
            if textures.starts_with(&from) || from.starts_with(&textures) {
                return Err("the pack is already in the textures folder".to_owned());
            }
            let mut files = Vec::new();
            gather(&from, &from, &mut files, 0);
            if files.is_empty() {
                return Err(crate::i18n::tf("{} is empty", &[&name]));
            }
            let mut target = textures.join(&name);
            let mut n = 2;
            while target.exists() {
                target = textures.join(format!("{name} ({n})"));
                n += 1;
            }
            let total = files.len();
            for (done, relative) in files.iter().enumerate() {
                let destination = target.join(relative);
                if let Some(parent) = destination.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| crate::i18n::tf("Cannot create {} ({})", &[&parent.display(), &error]))?;
                }
                std::fs::copy(from.join(relative), &destination).map_err(|error| crate::i18n::tf("Cannot copy {} ({})", &[&relative.display(), &error]))?;
                if done % 64 == 0 {
                    let _ = send.send(Copying::Progress { done, total });
                }
            }
            Ok(target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or(name))
        })();
        let _ = send.send(Copying::Done(result));
    });
    receive
}

/// every file under dir, as paths from root.
fn gather(root: &Path, dir: &Path, files: &mut Vec<PathBuf>, depth: u32) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && depth < 32 {
            gather(root, &path, files, depth + 1);
        } else if kind.is_file() {
            if let Ok(relative) = path.strip_prefix(root) {
                files.push(relative.to_path_buf());
            }
        }
    }
}

/// what the game file mods in a game's mods folder change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameFiles {
    /// files laid over the game's RomFS.
    pub romfs: usize,
    /// code.bin, code.ips and code.bps found.
    pub code: Vec<String>,
    pub exheader: bool,
}

impl GameFiles {
    pub fn any(&self) -> bool {
        self.romfs > 0 || !self.code.is_empty() || self.exheader
    }
}

/// looks at the game file mods in a game's mods folder.
pub fn game_files(mods: &Path) -> GameFiles {
    let mut files = Vec::new();
    for part in ["romfs", "romfs_ext"] {
        gather(&mods.join(part), &mods.join(part), &mut files, 0);
    }
    let code = ["code.bin", "code.ips", "code.bps"]
        .iter()
        .filter(|name| mods.join(name).is_file() || mods.join("exefs").join(name).is_file())
        .map(|name| (*name).to_owned())
        .collect();
    GameFiles { romfs: files.len(), code, exheader: mods.join("exheader.bin").is_file() }
}

/// a size in bytes as a person would read it.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        1_000_000..1_000_000_000 => format!("{:.0} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// a count with thin separators, 12 345.
pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fresc-packs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn packs_come_in_the_order_kept_and_new_ones_last() {
        let textures = folder("order");
        for name in ["Alpha", "beta", "Gamma"] {
            std::fs::create_dir_all(textures.join(name)).unwrap();
        }
        let kept = vec![PackChoice { folder: "Gamma".into(), enabled: false }, PackChoice { folder: "Gone".into(), enabled: true }];
        let found = find(&textures, &kept);
        let names: Vec<&str> = found.iter().map(|pack| pack.folder.as_str()).collect();
        assert_eq!(names, ["Gamma", "Alpha", "beta"]);
        assert!(!found[0].enabled && found[1].enabled);
        assert_eq!(active(&found), vec![textures.join("Alpha"), textures.join("beta")]);
        assert_eq!(choices(&found)[0], PackChoice { folder: "Gamma".into(), enabled: false });
        std::fs::write(textures.join("pack.json"), "{}").unwrap();
        assert_eq!(find(&textures, &kept)[0].folder, ROOT_PACK, "a pack.json at the top makes the folder one pack");
        std::fs::remove_dir_all(&textures).unwrap();
        assert!(find(&textures, &[]).is_empty());
    }

    #[test]
    fn a_pack_is_copied_in_beside_one_of_the_same_name() {
        let (from, textures) = (folder("from").join("HD Pack"), folder("into"));
        std::fs::create_dir_all(from.join("UI")).unwrap();
        std::fs::write(from.join("UI/tex1_8x8_00000000000000AA_13.png"), b"png").unwrap();
        std::fs::create_dir_all(textures.join("HD Pack")).unwrap();
        let receive = copy_in(from.clone(), textures.clone());
        let name = loop {
            match receive.recv().unwrap() {
                Copying::Done(result) => break result.unwrap(),
                Copying::Progress { .. } => {}
            }
        };
        assert_eq!(name, "HD Pack (2)");
        assert!(textures.join("HD Pack (2)/UI/tex1_8x8_00000000000000AA_13.png").is_file());
        std::fs::remove_dir_all(from.parent().unwrap()).unwrap();
        std::fs::remove_dir_all(&textures).unwrap();
    }

    #[test]
    fn game_file_mods_are_counted() {
        let mods = folder("game-files");
        std::fs::create_dir_all(mods.join("romfs/World")).unwrap();
        std::fs::write(mods.join("romfs/World/a.bin"), b"a").unwrap();
        std::fs::create_dir_all(mods.join("exefs")).unwrap();
        std::fs::write(mods.join("exefs/code.ips"), b"PATCH").unwrap();
        let files = game_files(&mods);
        assert_eq!(files, GameFiles { romfs: 1, code: vec!["code.ips".into()], exheader: false });
        assert!(files.any());
        std::fs::remove_dir_all(&mods).unwrap();
        assert!(!game_files(&mods).any());
    }

    #[test]
    fn sizes_and_counts_read_well() {
        assert_eq!(size(1), "1 KB");
        assert_eq!(size(312_000_000), "312 MB");
        assert_eq!(size(2_400_000_000), "2.4 GB");
        assert_eq!(count(12345), "12\u{202f}345");
        assert_eq!(count(999), "999");
    }
}

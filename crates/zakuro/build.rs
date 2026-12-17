//! the main thread runs the game's code, whose stack is 8 MiB on Linux
//! and only 1 MiB on Windows unless the program asks for more. on Windows
//! the executable also gets the game's icon, which ALBW keeps from the
//! player's copy as user/fresc.ico, once it is there (FRESC_ICON names
//! another file).

use std::path::PathBuf;
use std::process::Command;

mod hook_stamp;

fn main() {
    println!("cargo:rerun-if-changed=hook_stamp.rs");
    println!("cargo:rerun-if-changed=../../overrides");
    let hooks = hook_stamp::fingerprint(std::path::Path::new("../../overrides")).unwrap_or_default();
    println!("cargo:rustc-env=ALBW_HOOK_STAMP={hooks}");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=FRESC_ICON");
    let windows = std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|family| family == "windows");
    if windows {
        let stack = 8 << 20;
        match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
            Ok("msvc") => println!("cargo:rustc-link-arg-bins=/STACK:{stack}"),
            _ => println!("cargo:rustc-link-arg-bins=-Wl,--stack,{stack}"),
        }
        icon();
    }
}

/// links the game's icon into the executable, when it was kept and a
/// resource compiler is there.
fn icon() {
    let (Some(out), Some(manifest)) = (std::env::var_os("OUT_DIR"), std::env::var_os("CARGO_MANIFEST_DIR")) else { return };
    let out = PathBuf::from(out);
    let icon = std::env::var_os("FRESC_ICON").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(manifest).join("..").join("..").join("user").join("fresc.ico"));
    if !icon.is_file() {
        return;
    }
    println!("cargo:rerun-if-changed={}", icon.display());
    let script = out.join("fresc.rc");
    let path = icon.canonicalize().unwrap_or(icon).display().to_string().trim_start_matches(r"\\?\").replace('\\', "/");
    if std::fs::write(&script, format!("1 ICON \"{path}\"\n")).is_err() {
        return;
    }
    let compiled = match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("msvc") => {
            let res = out.join("fresc_icon.res");
            let status = Command::new("rc").arg("/nologo").arg("/fo").arg(&res).arg(&script).status();
            status.is_ok_and(|status| status.success()).then_some(res)
        }
        _ => {
            let object = out.join("fresc_icon.o");
            let status = Command::new("windres").arg("--input").arg(&script).arg("--output").arg(&object).arg("--output-format=coff").status();
            status.is_ok_and(|status| status.success()).then_some(object)
        }
    };
    match compiled {
        Some(path) => println!("cargo:rustc-link-arg-bins={}", path.display()),
        None => println!("cargo:warning=no resource compiler found, the executable keeps the default icon"),
    }
}

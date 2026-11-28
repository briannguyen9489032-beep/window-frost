//! Embeds the Window Frost application manifest (ComCtl32 v6 + PerMonitorV2) on Windows.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=window-frost.manifest");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR") else {
        return;
    };
    let manifest_path = PathBuf::from(manifest_dir).join("window-frost.manifest");
    if !manifest_path.is_file() {
        return;
    }

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest_path.display()
        );
        return;
    }

    let Some(out_dir) = std::env::var_os("OUT_DIR").map(PathBuf::from) else {
        return;
    };
    let rc_path = out_dir.join("window-frost-manifest.rc");
    let obj_path = out_dir.join("manifest.o");

    let manifest_rc_str = manifest_path.to_string_lossy().replace('\\', "/");
    let rc_contents = format!("1 24 \"{manifest_rc_str}\"\n");
    if std::fs::write(&rc_path, rc_contents).is_err() {
        return;
    }

    if compile_rc_to_coff(&rc_path, &obj_path) && obj_path.is_file() {
        println!("cargo:rustc-link-arg-bins={}", obj_path.display());
    }
}

fn compile_rc_to_coff(rc_path: &Path, obj_path: &Path) -> bool {
    let tools = ["llvm-windres", "windres", "x86_64-w64-mingw32-windres"];
    for tool in tools {
        let _ = std::fs::remove_file(obj_path);
        let status = Command::new(tool)
            .arg("--input")
            .arg(rc_path)
            .arg("--output")
            .arg(obj_path)
            .arg("--output-format=coff")
            .status();
        if let Ok(s) = status
            && s.success()
            && obj_path.is_file()
        {
            return true;
        }
    }
    false
}

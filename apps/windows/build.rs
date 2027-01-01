use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../../build/icons/posthutch.ico");
    println!("cargo:rerun-if-changed=../../build/icons/hicolor/64x64/apps/posthutch.png");
    println!("cargo:rerun-if-changed=ui/vmenu.html");
    println!("cargo:rerun-if-changed=ui/submenu.html");
    println!("cargo:rerun-if-changed=ui/drawer.html");
    println!("cargo:rerun-if-changed=ui/app.html");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let ico_path = manifest_dir
        .join("../../build/icons/posthutch.ico")
        .canonicalize()
        .unwrap_or_else(|_| manifest_dir.join("../../build/icons/posthutch.ico"));
    if !ico_path.exists() {
        println!("cargo:warning=posthutch.ico not found at {}", ico_path.display());
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());
    let rc_path = out_dir.join("posthutch.rc");
    let res_path = out_dir.join("posthutch.res");
    let ico_escaped = ico_path.to_string_lossy().replace('\\', "\\\\");
    let rc_content = format!("1 ICON \"{ico_escaped}\"\n");

    if let Err(e) = fs::write(&rc_path, rc_content) {
        println!("cargo:warning=failed to write posthutch.rc: {e}");
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_env == "msvc" {
        // Native Windows MSVC build (e.g. GitHub Actions windows-latest): use rc.exe if available.
        let rc_bin = env::var("RC").unwrap_or_else(|_| "rc.exe".to_owned());
        let status = Command::new(&rc_bin)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_path)
            .arg(&rc_path)
            .status();

        match status {
            Ok(s) if s.success() && res_path.exists() => {
                println!("cargo:rustc-link-arg-bins={}", res_path.display());
            }
            Ok(s) => {
                println!("cargo:warning={rc_bin} exited with status {s}");
            }
            Err(e) => {
                println!("cargo:warning=failed to run {rc_bin}: {e}");
            }
        }
        return;
    }

    let windres = if Path::new("/opt/homebrew/bin/x86_64-w64-mingw32-windres").exists() {
        "/opt/homebrew/bin/x86_64-w64-mingw32-windres"
    } else {
        "x86_64-w64-mingw32-windres"
    };

    let status = Command::new(windres)
        .arg("-i")
        .arg(&rc_path)
        .arg("-o")
        .arg(&res_path)
        .arg("-O")
        .arg("res")
        .status();

    match status {
        Ok(s) if s.success() && res_path.exists() => {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
        Ok(s) => {
            println!("cargo:warning=windres exited with status {s}");
        }
        Err(e) => {
            println!("cargo:warning=failed to run {windres}: {e}");
        }
    }
}

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/dictate.rc");
    println!("cargo:rerun-if-changed=assets/dictate.ico");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_env == "gnu" {
        let obj = out_dir.join("dictate_res.o");
        let status = Command::new("windres")
            .args([
                "assets/dictate.rc",
                "-O",
                "coff",
                "-o",
                obj.to_str().expect("utf8 path"),
            ])
            .status();
        match status {
            Ok(s) if s.success() => {
                println!("cargo:rustc-link-arg={}", obj.display());
            }
            Ok(s) => {
                println!("cargo:warning=windres exited with {s}; app icon skipped");
            }
            Err(e) => {
                println!("cargo:warning=windres not found ({e}); app icon skipped");
            }
        }
    } else if target_env == "msvc" {
        let res = out_dir.join("dictate_res.res");
        if let Ok(s) = Command::new("rc.exe")
            .args(["/fo", res.to_str().expect("utf8 path"), "assets/dictate.rc"])
            .status()
        {
            if s.success() {
                println!("cargo:rustc-link-arg={}", res.display());
            }
        }
    }
}

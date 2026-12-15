use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/notezero.rc");
    println!("cargo:rerun-if-changed=assets/notezero.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(
        env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by Cargo"),
    );
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set by Cargo"));
    let assets_dir = manifest_dir.join("assets");
    let rc_file = assets_dir.join("notezero.rc");

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    match target_env.as_str() {
        "gnu" => compile_with_windres(&rc_file, &assets_dir, &out_dir),
        "msvc" => compile_with_msvc_rc(&rc_file, &assets_dir, &out_dir),
        other => {
            println!(
                "cargo:warning=Skipping Windows resource embedding for unknown target env: {other}"
            );
        }
    }
}

fn compile_with_windres(rc_file: &Path, assets_dir: &Path, out_dir: &Path) {
    let out_obj = out_dir.join("notezero_res.o");
    let candidates = ["x86_64-w64-mingw32-windres", "windres"];

    for tool in candidates {
        let result = Command::new(tool)
            .arg("-I")
            .arg(assets_dir)
            .arg("-O")
            .arg("coff")
            .arg("-i")
            .arg(rc_file)
            .arg("-o")
            .arg(&out_obj)
            .status();

        match result {
            Ok(status) if status.success() => {
                println!("cargo:rustc-link-arg-bin=notezero={}", out_obj.display());
                return;
            }
            Ok(status) => {
                panic!(
                    "{tool} failed to compile {} (exit {status})",
                    rc_file.display()
                );
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                panic!("failed to invoke {tool}: {err}");
            }
        }
    }

    panic!(
        "No Windows resource compiler found in PATH (tried: {}). Install mingw-w64 binutils.",
        candidates.join(", ")
    );
}

fn compile_with_msvc_rc(rc_file: &Path, assets_dir: &Path, out_dir: &Path) {
    let out_res = out_dir.join("notezero_res.res");
    let candidates: [(&str, &[&str]); 2] = [("rc.exe", &["/nologo"]), ("llvm-rc", &[])];

    for (tool, extra_args) in candidates {
        let mut cmd = Command::new(tool);
        cmd.args(extra_args)
            .arg("/I")
            .arg(assets_dir)
            .arg("/fo")
            .arg(&out_res)
            .arg(rc_file);

        match cmd.status() {
            Ok(status) if status.success() => {
                println!("cargo:rustc-link-arg-bin=notezero={}", out_res.display());
                return;
            }
            Ok(status) => {
                panic!(
                    "{tool} failed to compile {} (exit {status})",
                    rc_file.display()
                );
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                panic!("failed to invoke {tool}: {err}");
            }
        }
    }

    println!(
        "cargo:warning=Neither rc.exe nor llvm-rc found in PATH; Windows icon and version metadata were not embedded."
    );
}

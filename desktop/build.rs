use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    println!("cargo:rerun-if-changed=../assets/logo/feathercam.ico");
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let icon_path = manifest_dir.join("../assets/logo/feathercam.ico");
    let icon_path = icon_path.to_str().expect("icon path must be UTF-8");
    let icon_path = icon_path.replace('\\', "/");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let resource = out_dir.join("feathercam.rc");
    let object = out_dir.join("feathercam-icon.o");
    fs::write(&resource, format!("1 ICON \"{icon_path}\"\n"))
        .expect("could not write FeatherCam resource script");

    let status = Command::new("windres")
        .args(["-O", "coff"])
        .arg(&resource)
        .arg(&object)
        .status()
        .expect("could not start windres (install MinGW and add it to PATH)");
    assert!(status.success(), "windres failed with {status}");
    println!("cargo:rustc-link-arg-bin=feathercam={}", object.display());
}

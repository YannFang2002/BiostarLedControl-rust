// Shared Windows icon and manifest handling. Only the application binaries receive these
// linker arguments, so cargo test never needs elevation or a graphical desktop.
use std::{env, fs, path::PathBuf, process::Command};

fn resource_compiler() -> PathBuf {
    if let Some(rc) = env::var_os("RC") {
        return rc.into();
    }
    let query = Command::new("reg.exe")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots",
            "/v",
            "KitsRoot10",
        ])
        .output()
        .expect("query Windows SDK install path");
    let stdout = String::from_utf8_lossy(&query.stdout);
    if let Some((_, sdk)) = stdout.split_once("REG_SZ") {
        let bin = PathBuf::from(sdk.trim()).join("bin");
        if let Ok(entries) = fs::read_dir(bin)
            && let Some(path) = entries
                .flatten()
                .map(|entry| entry.path().join("x64/rc.exe"))
                .filter(|path| path.is_file())
                .max()
        {
            return path;
        }
    }
    "rc.exe".into()
}

fn resources(binary: &str, desktop: bool) {
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    println!("cargo:rerun-if-env-changed=RC");
    println!("cargo:rerun-if-changed=../../assets/BiostarLedControl.ico");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let rc = out.join("application.rc");
    let res = out.join("application.res");
    let mut input = String::from("1 ICON \"../../assets/BiostarLedControl.ico\"\n");
    if desktop {
        println!("cargo:rerun-if-changed=app.manifest");
        let mut xml = fs::read_to_string("app.manifest").expect("read desktop manifest");
        if env::var_os("CARGO_FEATURE_SIMULATION_ONLY").is_some() {
            xml = xml.replace("requireAdministrator", "asInvoker");
        }
        fs::write(out.join("desktop.manifest"), xml).expect("write desktop manifest");
        input.push_str("1 24 \"desktop.manifest\"\n");
        println!("cargo:rustc-link-arg-bin={binary}=/MANIFEST:NO");
    }
    fs::write(&rc, input).expect("write icon resource script");
    let result = Command::new(resource_compiler())
        .arg("/nologo")
        .arg("/I")
        .arg(&out)
        .arg("/fo")
        .arg(&res)
        .arg(rc)
        .status()
        .expect("install Windows SDK or set RC");
    assert!(result.success(), "Windows SDK resource compilation failed");
    println!("cargo:rustc-link-arg-bin={binary}={}", res.display());
}

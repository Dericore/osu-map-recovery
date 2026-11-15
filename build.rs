fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        let output =
            std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("app-resource.o");
        let status = std::process::Command::new("windres")
            .args(["app.rc", "-O", "coff", "-o"])
            .arg(&output)
            .status()
            .expect("windres is required (MinGW bin folder must be on PATH)");
        assert!(status.success(), "Resource compilation failed");
        println!("cargo:rustc-link-arg={}", output.display());
    } else {
        let output =
            std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("app-resource.res");
        let status = std::process::Command::new("rc.exe")
            .arg("/nologo")
            .arg(format!("/fo{}", output.display()))
            .arg("app.rc")
            .status()
            .expect("Windows SDK resource compiler rc.exe is required");
        assert!(status.success(), "Resource compilation failed");
        println!("cargo:rustc-link-arg={}", output.display());
        println!("cargo:rustc-link-arg=/MANIFEST:NO");
    }
}

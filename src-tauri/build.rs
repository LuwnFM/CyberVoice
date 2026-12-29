fn odin_input() {
    println!("cargo:rerun-if-changed=../odin/input");
    println!("cargo:rerun-if-env-changed=ODIN");
    let (target, ext) = match std::env::var("TARGET").unwrap().as_str() {
        "x86_64-pc-windows-msvc" => ("windows_amd64", "obj"),
        "x86_64-unknown-linux-gnu" => ("linux_amd64", "o"),
        other => panic!("No Odin input target for {other}. Use --no-default-features."),
    };
    let obj = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap())
        .join(format!("cv_input.{ext}"));
    let status =
        std::process::Command::new(std::env::var_os("ODIN").unwrap_or_else(|| "odin".into()))
            .args([
                "build",
                "../odin/input",
                "-build-mode:obj",
                "-no-entry-point",
                "-no-thread-local",
                "-default-to-nil-allocator",
                "-o:speed",
            ])
            .arg(format!("-target:{target}"))
            .arg(format!("-out:{}", obj.display()))
            .status()
            .expect("Install Odin or use --no-default-features");
    assert!(status.success() && obj.is_file(), "Odin input build failed");
    println!("cargo:rustc-link-arg={}", obj.display());
}

fn main() {
    if cfg!(feature = "odin-input") {
        odin_input();
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        // sherpa-onnx-sys copies its shared objects beside the examples.
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        tauri_build::build();
    }
}

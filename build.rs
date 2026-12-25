use std::{env, path::PathBuf, process::Command};

fn compile(rustc: &std::ffi::OsStr, target: &str, source: &PathBuf, output: &PathBuf) {
    let status = Command::new(rustc)
        .arg("--crate-type=cdylib")
        .arg("--crate-name=stellarmeter_shim")
        .arg("--edition=2024")
        .arg("--target")
        .arg(target)
        .arg("-O")
        .arg("-A")
        .arg("warnings")
        .arg("-o")
        .arg(output)
        .arg(source)
        .status()
        .expect("failed to invoke rustc for Rainmeter plugin shim");
    assert!(status.success(), "failed to compile {}", source.display());
}

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let target = env::var("TARGET").unwrap();
    let rustc = env::var_os("RUSTC").unwrap();
    let shim = manifest.join("src").join("measure").join("plugin_shim.rs");
    let output = out_dir.join("Rainmeter.dll");
    compile(&rustc, &target, &shim, &output);
    for (name, source) in [
        ("plugin_api.dll", "tests/fixtures/plugin_api.rs"),
        ("plugin_old.dll", "tests/fixtures/plugin_old.rs"),
    ] {
        let source = manifest.join(source);
        compile(&rustc, &target, &source, &out_dir.join(name));
        println!("cargo:rerun-if-changed={}", source.display());
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/measure/plugin_shim.rs");
    println!("cargo:rerun-if-changed=src/measure/plugin_abi.rs");
}

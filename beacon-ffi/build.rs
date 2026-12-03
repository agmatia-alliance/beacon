use std::env;
use std::path::PathBuf;

fn main() {
    let crate_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set");
    let out_header = PathBuf::from(&crate_dir)
        .join("include")
        .join("beacon_framework.h");

    println!("cargo:rerun-if-changed=src/c_api.rs");
    println!("cargo:rerun-if-changed=cbindgen.toml");

    if let Ok(bindings) = cbindgen::generate(&crate_dir) {
        bindings.write_to_file(out_header);
    }
}
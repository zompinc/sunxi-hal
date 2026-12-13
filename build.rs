//! Build script: cargo compiles and runs it before building the crate, like
//! an MSBuild target that runs before compilation. It puts the linker
//! scripts on the linker search path for crates that link against this one:
//! a program passes `-Tlink.x` (SRAM A1), `-Tlink-dram.x` (DRAM) or
//! `-Tlink-boot.x` (boot-select, at the top of DRAM), and each includes
//! `sections.x`.

use std::{env, fs, path::PathBuf};

const SCRIPTS: [&str; 4] = ["link.x", "link-dram.x", "link-boot.x", "sections.x"];

fn main() {
    if env::var_os("CARGO_FEATURE_RT").is_none() {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    for script in SCRIPTS {
        fs::copy(script, out.join(script)).unwrap_or_else(|e| panic!("copying {script}: {e}"));
        println!("cargo:rerun-if-changed={script}");
    }
    println!("cargo:rustc-link-search={}", out.display());
}

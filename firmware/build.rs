//! Stamps the programs' version from git before the crate compiles: the
//! analog of the `MSBuild` target that `Nerdbank.GitVersioning` runs before a
//! .NET build, reading the `version.json` at the repository root.
//! `env!("FIRMWARE_VERSION")` in the programs reads it.

use std::process::Command;

use nerdbank_gitversioning::{GitContext, GitEngine, VersionOracle};

/// The programs in `src/bin` that run from DRAM rather than SRAM A1.
const DRAM_PROGRAMS: &[&str] = &[
    "cache-check",
    "rng-check",
    "dram-test",
    "bt-host",
    "wifi-ap",
    "wifi-net",
    "wifi-bt",
    "spi-flash",
    "spi-write",
    "slot-write",
    "sd-card",
    "usb-host-check",
    "usb-earphones",
    "usb-headset",
];

fn main() {
    let version = nbgv_version().unwrap_or_else(|reason| {
        // Not worth failing a build over, but worth saying why it looks odd.
        println!("cargo:warning=falling back to git describe: {reason}");
        git(&["describe", "--tags", "--always", "--dirty"])
            .unwrap_or_else(|| "0.0.0-unknown".to_owned())
    });
    println!("cargo:rustc-env=FIRMWARE_VERSION={version}");

    // Each program links into SRAM A1 (link.x), or if listed into DRAM
    // (link-dram.x); boot-select links at the top of DRAM (link-boot.x).
    // The sunxi-hal crate puts all three on the search path.
    println!("cargo:rerun-if-changed=src/bin");
    for entry in std::fs::read_dir("src/bin").expect("reading src/bin") {
        let path = entry.expect("reading src/bin").path();
        let Some(bin) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let script = if bin == "boot-select" {
            "link-boot.x"
        } else if DRAM_PROGRAMS.contains(&bin) {
            "link-dram.x"
        } else {
            "link.x"
        };
        println!("cargo:rustc-link-arg-bin={bin}=-T{script}");
    }

    println!("cargo:rerun-if-changed=../version.json");
    // Rerun on a commit or checkout. In a worktree `.git` is a file, so ask
    // git where HEAD, its log and the index are rather than naming `.git/HEAD`.
    for path in ["HEAD", "logs/HEAD", "index"] {
        if let Some(p) = git(&["rev-parse", "--git-path", path]) {
            println!("cargo:rerun-if-changed={p}");
        }
    }
}

/// The version Nerdbank.GitVersioning calculates from `version.json` and the
/// number of commits since it last changed.
fn nbgv_version() -> Result<String, String> {
    let context = GitContext::create(".", None, GitEngine::ReadOnly)
        .map_err(|e| format!("opening the repository: {e}"))?;
    let oracle =
        VersionOracle::new(&context, None).map_err(|e| format!("calculating the version: {e}"))?;
    Ok(oracle.assembly_informational_version())
}

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

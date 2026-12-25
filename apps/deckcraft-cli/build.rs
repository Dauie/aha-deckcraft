//! Bind the command-line tool to the app's build channel and version. A file name or a run-time variable cannot opt in.
#[path = "../deckcraft/src/build_channel.rs"]
#[allow(dead_code)] // The app's build script and tests use the rest.
mod build_channel;

fn main() -> Result<(), String> {
    use std::env::{self, VarError};
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../deckcraft/src/build_channel.rs");
    println!("cargo:rerun-if-env-changed=DECKCRAFT_BUILD_CHANNEL");
    println!("cargo:rerun-if-env-changed=DECKCRAFT_VERSION");
    let nightly = match env::var("DECKCRAFT_BUILD_CHANNEL").as_deref() {
        Ok("nightly-v1") => true,
        Ok("stable" | "") | Err(VarError::NotPresent) => false,
        _ => return Err("unsupported DECKCRAFT_BUILD_CHANNEL (expected stable or nightly-v1)".into()),
    };
    let feed = || {
        env::var("DECKCRAFT_VERSION")
            .ok()
            .filter(|v| build_channel::is_nightly_version(v))
            .ok_or("nightly-v1 requires DECKCRAFT_VERSION (expected X.Y.Z-nightly.YYYYMMDD.<run>.<attempt>.g<sha12>)")
    };
    let (command, display, version) = if nightly {
        ("aha-limelight-nightly-cli", "Aha Limelight Nightly", feed()?)
    } else {
        ("aha-limelight-cli", "Aha Limelight", env::var("CARGO_PKG_VERSION").map_err(|_| "Missing package version")?)
    };
    println!("cargo:rustc-env=AHA_CLI_COMMAND={command}");
    println!("cargo:rustc-env=AHA_CLI_DISPLAY={display}");
    println!("cargo:rustc-env=AHA_CLI_VERSION={version}");
    Ok(())
}

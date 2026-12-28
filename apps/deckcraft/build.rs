//! Windows only: embed the app icon and version info (VERSIONINFO) into `deckcraft.exe`, so it
//! shows in Explorer, the taskbar, the Start menu and Alt-Tab.
//!
//! On every other target this does nothing. A missing resource compiler is a warning, so a
//! cross-compile from macOS or Linux still links, unless `DECKCRAFT_REQUIRE_WINRES=1` turns it
//! into an error (for release builds).
//!
//! `DECKCRAFT_BUILD_CHANNEL=nightly-v1` selects the Nightly flavor: `cfg(deckcraft_nightly_v1)`,
//! the deeper nightly icon, `ProductName "DeckCraft Nightly"` and the exact prepared
//! `DECKCRAFT_VERSION` as ProductVersion (the Launcher checks ProductVersion, not FileVersion).

#[path = "src/build_channel.rs"]
mod build_channel;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DECKCRAFT_BUILD_CHANNEL");
    println!("cargo:rustc-check-cfg=cfg(deckcraft_nightly_v1)");
    let nightly = match std::env::var("DECKCRAFT_BUILD_CHANNEL").as_deref() {
        Ok("nightly-v1") => {
            println!("cargo:rustc-cfg=deckcraft_nightly_v1");
            true
        }
        // An empty value (an unset CI input) means the default stable build.
        Ok("stable" | "") | Err(std::env::VarError::NotPresent) => false,
        _ => {
            eprintln!("unsupported DECKCRAFT_BUILD_CHANNEL (expected stable or nightly-v1)");
            std::process::exit(1);
        }
    };
    println!("cargo:rerun-if-changed=../../assets/app-icon/deckcraft.ico");
    println!("cargo:rerun-if-changed=../../assets/app-icon/deckcraft-nightly.ico");
    println!("cargo:rerun-if-env-changed=DECKCRAFT_REQUIRE_WINRES");
    println!("cargo:rerun-if-env-changed=DECKCRAFT_VERSION");
    let built_version = if nightly {
        match std::env::var("DECKCRAFT_VERSION") {
            Ok(version) if build_channel::is_nightly_version(&version) => version,
            _ => {
                eprintln!("nightly-v1 requires DECKCRAFT_VERSION (expected X.Y.Z-nightly.YYYYMMDD.<run>.<attempt>.g<sha12>)");
                std::process::exit(1);
            }
        }
    } else {
        std::env::var("CARGO_PKG_VERSION").unwrap_or_default()
    };
    println!("cargo:rustc-env=DECKCRAFT_BUILT_VERSION={built_version}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon(build_channel::windows_icon_path(nightly))
        .set("ProductName", if nightly { "Aha Limelight Nightly" } else { "Aha Limelight" })
        .set("FileDescription", if nightly { "Aha Limelight Nightly presentations" } else { "Aha Limelight presentations" })
        .set("CompanyName", "Aha Studio contributors")
        .set("LegalCopyright", "Copyright (c) the DeckCraft authors. MIT OR Apache-2.0.")
        .set("OriginalFilename", if nightly { "aha-limelight-nightly.exe" } else { "aha-limelight.exe" })
        .set("InternalName", if nightly { "aha-limelight-nightly" } else { "aha-limelight" });
    // Explicit for both channels; the launch protocol still uses the original CLI name.
    res.set("ProductVersion", &built_version);
    res.set("Comments", if nightly { "aha-limelight-nightly/nightly-v1" } else { "aha-limelight/stable" });
    if let Err(e) = res.compile() {
        if std::env::var_os("DECKCRAFT_REQUIRE_WINRES").is_some() {
            eprintln!("embedding Windows resources failed: {e}");
            std::process::exit(1);
        }
        println!("cargo:warning=deckcraft.exe built without icon/version resources: {e}");
    }
}

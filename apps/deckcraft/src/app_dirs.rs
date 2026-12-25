//! Settings, recovery and the user dictionary are scoped to one Aha channel.

use std::path::PathBuf;
use std::sync::OnceLock;

/// The marker file of a portable copy, beside its executable.
pub const PORTABLE_MARKERS: [&str; 1] = ["portable.txt"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The isolated Nightly profile root (from `--launch-profile nightly-v1` or direct self-isolation).
    Override,
    /// The platform convention (stable).
    Platform,
}

#[derive(Clone, Debug)]
pub struct DataDir {
    pub dir: Option<PathBuf>,
    pub mode: Mode,
}

/// The data directory for this process, resolved once.
pub fn current() -> &'static DataDir {
    static DIR: OnceLock<DataDir> = OnceLock::new();
    selected(&DIR, crate::studio_profile::root())
}

fn selected<'a>(slot: &'a OnceLock<DataDir>, root: &std::path::Path) -> &'a DataDir {
    slot.get_or_init(|| DataDir { dir: Some(root.to_path_buf()), mode: Mode::Override })
}

/// The per-user settings directory (see the module docs).
pub fn config_dir() -> Option<PathBuf> {
    current().dir.clone()
}

#[cfg(test)]
pub use crate::platform_dir::platform_dir;

/// Only the directory selected at startup may supply recovery data.
fn recovery_dir_for(current: &DataDir) -> Option<PathBuf> {
    match current {
        DataDir { dir: Some(root), mode: Mode::Override } => Some(root.join("Recovery")),
        _ => None, // Never fall back to a foreign recovery folder.
    }
}

/// [`recovery_dir_for`] for this process.
pub fn recovery_dir() -> Option<PathBuf> {
    recovery_dir_for(current())
}

/// Both Aha channels store their dictionary in the selected root.
fn user_dictionary_for(current: &DataDir) -> Option<PathBuf> {
    match current {
        DataDir { dir: Some(root), mode: Mode::Override } => Some(root.join("Dictionaries").join("user.dic")),
        _ => None,
    }
}

/// [`user_dictionary_for`] for this process.
pub fn user_dictionary() -> Option<PathBuf> {
    user_dictionary_for(current())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::ffi::OsString;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, OsString> {
        pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
    }

    #[test]
    fn platform_dirs_follow_the_platform_convention() {
        let home = if cfg!(windows) { r"C:\Users\me" } else { "/home/me" };
        let env = env(&[("HOME", home), ("APPDATA", r"C:\Users\me\AppData\Roaming"), ("XDG_CONFIG_HOME", "/xdg/config")]);
        let dir = platform_dir(|k| env.get(k).cloned()).expect("a platform directory");
        if cfg!(target_os = "macos") {
            assert_eq!(dir, PathBuf::from(home).join("Library/Application Support/DeckCraft"));
        } else if cfg!(windows) {
            assert_eq!(dir, PathBuf::from(r"C:\Users\me\AppData\Roaming").join("DeckCraft"));
        } else {
            assert_eq!(dir, PathBuf::from("/xdg/config").join("deckcraft"));
        }
    }

    /// A selected profile owns both paths. No fallback when unselected.
    #[test]
    fn the_nightly_profile_owns_recovery_and_the_dictionary() {
        let root = PathBuf::from("/nightly-data/profiles/deckcraft");
        let profile = DataDir { dir: Some(root.clone()), mode: Mode::Override };
        assert_eq!(recovery_dir_for(&profile), Some(root.join("Recovery")));
        assert_eq!(user_dictionary_for(&profile), Some(root.join("Dictionaries").join("user.dic")));
        let stable = DataDir { dir: None, mode: Mode::Platform };
        assert_eq!(user_dictionary_for(&stable), None);
        assert_eq!(recovery_dir_for(&stable), None);
    }

    /// The process resolves its data directory once; every caller must get that same decision.
    #[test]
    fn the_data_directory_is_resolved_once() {
        let slot = OnceLock::new();
        let root = PathBuf::from("fixture");
        let resolved = selected(&slot, &root);
        assert!(std::ptr::eq(resolved, selected(&slot, &root.join("other"))));
        assert_eq!(resolved.dir.as_ref(), Some(&root));
        assert_eq!(resolved.mode, Mode::Override);
    }
}

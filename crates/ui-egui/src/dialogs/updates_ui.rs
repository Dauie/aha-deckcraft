//! User-initiated compatibility commands only. No feed, network client, timer or installer.

pub const STORE_ONLY: &str = "This edition receives updates only through Aha Store.";

pub(crate) const NIGHTLY_UPDATES: &str = STORE_ONLY;

pub(crate) fn request_check(_app: &mut crate::SlideApp) -> Result<(), String> {
    Err(STORE_ONLY.to_owned())
}

pub(crate) fn offer(_app: &mut crate::SlideApp, _tag: &str) -> Result<(), String> {
    Err(STORE_ONLY.to_owned())
}

// The host invokes all registered panel renderers. No updater dialog is registered here.
pub(crate) fn run(_app: &mut crate::SlideApp, _ctx: &egui::Context, _host: &mut craft::ui::dialog::DialogHost) {}

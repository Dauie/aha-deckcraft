use craft::host::PickId;

/// A retained browser write, in physical completion order.
pub struct CompletedBrowserSave {
    pub ticket: PickId,
    pub displaced: Option<u64>,
    /// Picker suggestion after a differently named file was written. Not a saved path.
    pub suggested_name: Option<String>,
}

/// Optional browser services.
#[derive(Default)]
pub struct Services {
    /// Presenter popup link; absent on native hosts.
    pub presenter: Option<Box<dyn craft::web_host::link::WindowLink>>,
    /// Standalone browser only: the tickets whose exact answers can now be taken.
    pub take_browser_saves: Option<Box<dyn FnMut() -> Vec<CompletedBrowserSave>>>,
}

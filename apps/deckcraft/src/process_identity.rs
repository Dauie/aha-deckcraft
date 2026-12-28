//! Set and read back the Aha process identity before the first native window.

use std::sync::OnceLock;

#[derive(Clone, Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("{0}")]
    Configuration(String),
}

pub fn initialize(app_id: &str) -> Result<(), IdentityError> {
    configure(cfg!(windows), app_id, |id| {
        static RESULT: OnceLock<Result<(), String>> = OnceLock::new();
        RESULT
            .get_or_init(|| {
                #[cfg(windows)]
                {
                    winsafe::SetCurrentProcessExplicitAppUserModelID(id)
                        .map_err(|error| format!("cannot set the Windows identity: {error}"))?;
                    let actual = winsafe::GetCurrentProcessExplicitAppUserModelID()
                        .map_err(|error| format!("cannot read back the Windows identity: {error}"))?;
                    if actual != id {
                        return Err("the native Windows identity did not match the selected Aha channel".into());
                    }
                    Ok(())
                }
                #[cfg(not(windows))]
                {
                    let _ = id;
                    Ok(())
                }
            })
            .clone()
    })
    .map_err(IdentityError::Configuration)
}

fn configure(explicit_windows: bool, app_id: &str, set: impl FnOnce(&str) -> Result<(), String>) -> Result<(), String> {
    if explicit_windows { set(app_id) } else { Ok(()) }
}

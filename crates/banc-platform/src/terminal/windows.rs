use super::HiddenError;

/// The only question asked this way is on the server, which runs on Linux.
pub(super) fn read_hidden(_prompt: &str) -> Result<String, HiddenError> {
    Err(HiddenError::NoTerminal)
}

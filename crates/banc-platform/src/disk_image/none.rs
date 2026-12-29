use std::path::Path;

pub(super) fn attach(_image: &Path, _at: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub(super) fn detach(_at: &Path) -> std::io::Result<()> {
    Ok(())
}

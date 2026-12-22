use std::future::Future;
use std::time::Duration;

use super::{Tray, TrayError, TrayStatus};

pub(super) fn run<S, F>(
    _: Tray,
    _: Duration,
    _: S,
    _: impl FnMut() + 'static,
) -> Result<(), TrayError>
where
    S: FnMut() -> F + Send + 'static,
    F: Future<Output = TrayStatus>,
{
    Err(TrayError::Unsupported)
}

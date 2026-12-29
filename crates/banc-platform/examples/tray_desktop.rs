//! Shows the icon of the session helper on the bus of `argv[1]`, like a
//! desktop. `cargo xtask idle-bench` measures the helper next to it.

#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    use std::io::Write;

    let socket = std::env::args_os()
        .nth(1)
        .ok_or(std::io::ErrorKind::InvalidInput)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            // Whoever waits for this program must not wait for ever.
            let limit = std::time::Duration::from_secs(30);
            let start = banc_platform::tray::Desktop::start(socket.as_ref());
            let mut desktop = tokio::time::timeout(limit, start).await??;
            desktop.show().await?;
            writeln!(std::io::stdout(), "shown")?;
            desktop.stay().await
        })
}

#[cfg(not(target_os = "linux"))]
fn main() {}

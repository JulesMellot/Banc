//! Runs [`banc_tunnel::relay`] beside PostgreSQL.
//! Usage: `banc-library-relay <socket file> <address of PostgreSQL>`

use std::error::Error;
use std::net::SocketAddr;
use std::path::PathBuf;

use banc_platform::local::LocalListener;

fn main() -> Result<(), Box<dyn Error>> {
    if !banc_tunnel::relay::is_supported() {
        return Err("the relay runs beside PostgreSQL, in its Linux container".into());
    }
    let mut arguments = std::env::args_os().skip(1);
    let usage = "usage: banc-library-relay <socket file> <address of PostgreSQL>";
    let socket = PathBuf::from(arguments.next().ok_or(usage)?);
    let database: SocketAddr = arguments
        .next()
        .and_then(|address| address.to_str()?.parse().ok())
        .ok_or(usage)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        banc_tunnel::relay::serve(LocalListener::bind(&socket)?, database).await;
        Ok(())
    })
}

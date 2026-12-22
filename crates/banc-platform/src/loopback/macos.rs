use std::io::Error;
use std::net::IpAddr;
use std::process::Command;

/// Needs the rights of the service.
pub(super) fn add(ip: IpAddr) -> Result<(), Error> {
    let output = Command::new("/sbin/ifconfig")
        .args(["lo0", "alias", &ip.to_string(), "up"])
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        let reason = String::from_utf8_lossy(&output.stderr);
        Err(Error::other(format!(
            "ifconfig lo0 alias: {}",
            reason.trim()
        )))
    }
}

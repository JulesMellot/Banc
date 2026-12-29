use std::io::Error;
use std::net::IpAddr;
use std::process::{Command, Stdio};

pub(super) fn add(_ip: IpAddr, missing: Error) -> Result<(), Error> {
    Err(missing)
}

pub(super) fn remove(_ip: IpAddr) -> Result<(), Error> {
    Ok(())
}

pub(super) fn listening() -> Option<Vec<u16>> {
    let mut command = Command::new("netstat");
    crate::process::without_console(&mut command);
    let output = command
        .args(["-an", "-p", "TCP"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    Some(parse(&String::from_utf8_lossy(&output.stdout)))
}

/// Without the name of the state, which is in the language of Windows: only
/// a program that listens has no port on the other side.
fn parse(table: &str) -> Vec<u16> {
    let port = |line: &str| {
        let mut columns = line.split_whitespace().skip(1);
        let port = columns.next()?.strip_prefix("0.0.0.0:")?;
        (columns.next()? == "0.0.0.0:0")
            .then(|| port.parse().ok())
            .flatten()
    };
    table.lines().filter_map(port).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_of_netstat() {
        let table = "\r\nConnexions actives\r\n\r\n\
             \x20 Proto  Adresse locale         Adresse distante       \u{c9}tat\r\n\
             \x20 TCP    0.0.0.0:50059          0.0.0.0:0              LISTENING\r\n\
             \x20 TCP    127.0.0.2:5432         0.0.0.0:0              LISTENING\r\n\
             \x20 TCP    192.0.2.4:50060        192.0.2.9:443          ESTABLISHED\r\n";
        assert_eq!(parse(table), [50059]);
    }
}

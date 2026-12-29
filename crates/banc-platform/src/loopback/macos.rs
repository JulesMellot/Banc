use std::io::Error;
use std::net::IpAddr;
use std::process::{Command, Stdio};

pub(super) fn add(ip: IpAddr, _missing: Error) -> Result<(), Error> {
    ifconfig(&["lo0", "alias", &ip.to_string(), "up"])
}

pub(super) fn remove(ip: IpAddr) -> Result<(), Error> {
    ifconfig(&["lo0", "-alias", &ip.to_string()])
}

/// Needs the rights of the service.
fn ifconfig(arguments: &[&str]) -> Result<(), Error> {
    let output = Command::new("/sbin/ifconfig").args(arguments).output()?;
    if output.status.success() {
        Ok(())
    } else {
        let reason = String::from_utf8_lossy(&output.stderr);
        Err(Error::other(format!(
            "ifconfig {}: {}",
            arguments.join(" "),
            reason.trim()
        )))
    }
}

pub(super) fn listening() -> Option<Vec<u16>> {
    let output = Command::new("/usr/sbin/netstat")
        .args(["-an", "-p", "tcp"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    Some(parse(&String::from_utf8_lossy(&output.stdout)))
}

fn parse(table: &str) -> Vec<u16> {
    let port = |line: &str| {
        let mut columns = line.split_whitespace().skip(3);
        let port = columns.next()?.strip_prefix("*.")?;
        (columns.nth(1)? == "LISTEN")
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
        let table = "Active Internet connections (including servers)\n\
             Proto Recv-Q Send-Q  Local Address          Foreign Address        (state)\n\
             tcp4       0      0  *.50059                *.*                    LISTEN\n\
             tcp4       0      0  127.0.0.2.5432         *.*                    LISTEN\n\
             tcp4       0      0  192.0.2.4.50060        192.0.2.9.443          ESTABLISHED\n\
             tcp46      0      0  *.50061                *.*                    LISTEN\n\
             tcp4       0      0  *.50062                *.*                    CLOSED\n";
        assert_eq!(parse(table), [50059, 50061]);
    }
}

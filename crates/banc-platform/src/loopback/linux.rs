use std::io::Error;
use std::net::IpAddr;

pub(super) fn add(_ip: IpAddr, missing: Error) -> Result<(), Error> {
    Err(missing)
}

pub(super) fn remove(_ip: IpAddr) -> Result<(), Error> {
    Ok(())
}

pub(super) fn listening() -> Option<Vec<u16>> {
    let read = |file: &str| std::fs::read_to_string(file).ok();
    let mut ports = parse(&read("/proc/net/tcp")?);
    // Not there without IPv6.
    ports.extend(parse(&read("/proc/net/tcp6").unwrap_or_default()));
    Some(ports)
}

fn parse(table: &str) -> Vec<u16> {
    const LISTEN: &str = "0A";
    let port = |line: &str| {
        let mut columns = line.split_whitespace().skip(1);
        let (ip, port) = columns.next()?.split_once(':')?;
        let everywhere = ip.bytes().all(|digit| digit == b'0');
        (everywhere && columns.nth(1)? == LISTEN)
            .then(|| u16::from_str_radix(port, 16).ok())
            .flatten()
    };
    table.lines().filter_map(port).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_of_the_kernel() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue\n\
             0: 00000000:C38B 00000000:0000 0A 00000000:00000000\n\
             1: 0200007F:1538 00000000:0000 0A 00000000:00000000\n\
             2: 00000000:C38C 0100007F:1F90 01 00000000:00000000\n\
             3: 00000000000000000000000000000000:C38D 00000000000000000000000000000000:0000 0A 0\n";
        assert_eq!(parse(table), [50059, 50061]);
    }
}

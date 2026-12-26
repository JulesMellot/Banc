//! Asks what address a socket has on the Internet (RFC 8489, the binding
//! request and nothing else). The service sees this address and the time.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

const BINDING: u16 = 0x0001;
const SUCCESS: u16 = 0x0101;
const COOKIE: u32 = 0x2112_A442;
const XOR_MAPPED_ADDRESS: u16 = 0x0020;
const IPV4: u8 = 1;

pub type Transaction = [u8; 12];

pub fn question(transaction: &Transaction) -> [u8; 20] {
    let mut packet = [0; 20];
    packet[..2].copy_from_slice(&BINDING.to_be_bytes());
    packet[4..8].copy_from_slice(&COOKIE.to_be_bytes());
    packet[8..].copy_from_slice(transaction);
    packet
}

/// The address in an answer to this question. Over IPv4 only.
pub fn answer(packet: &[u8], transaction: &Transaction) -> Option<SocketAddr> {
    let (header, mut rest) = packet.split_first_chunk::<20>()?;
    let word = |at: usize| u16::from_be_bytes([header[at], header[at + 1]]);
    if word(0) != SUCCESS
        || header[4..8] != COOKIE.to_be_bytes()
        || header[8..] != transaction[..]
        || usize::from(word(2)) != rest.len()
    {
        return None;
    }
    while let Some((head, body)) = rest.split_first_chunk::<4>() {
        let kind = u16::from_be_bytes([head[0], head[1]]);
        let length = usize::from(u16::from_be_bytes([head[2], head[3]]));
        let value = body.get(..length)?;
        if kind == XOR_MAPPED_ADDRESS {
            let &[_, IPV4, p1, p2, a, b, c, d] = value else {
                return None;
            };
            let port = u16::from_be_bytes([p1, p2]) ^ (COOKIE >> 16) as u16;
            let ip = u32::from_be_bytes([a, b, c, d]) ^ COOKIE;
            return Some((IpAddr::V4(Ipv4Addr::from(ip)), port).into());
        }
        rest = body.get(length.next_multiple_of(4)..)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of RFC 5769, section 2.2.
    const SAMPLE: &str = "0101003c2112a442b7e7a701bc34d686fa87dfae\
        8022000b7465737420766563746f7220\
        002000080001a147e112a643\
        000800142b91f599fd9e90c38c7489f92af9ba53f06be7d7\
        80280004c07d4c96";

    #[test]
    fn the_address_is_read() {
        let packet = data_encoding::HEXLOWER.decode(SAMPLE.as_bytes()).unwrap();
        let transaction: Transaction = packet[8..20].try_into().unwrap();
        assert_eq!(
            answer(&packet, &transaction),
            Some("192.0.2.1:32853".parse().unwrap())
        );
        assert_eq!(answer(&packet, &[0; 12]), None, "another question");
        for length in 0..44 {
            assert_eq!(answer(&packet[..length], &transaction), None);
        }
        let mut lies = packet.clone();
        // A length that goes past the end.
        lies[22] = 0xff;
        assert_eq!(answer(&lies, &transaction), None);
        assert_eq!(answer(&question(&transaction), &transaction), None);
    }
}

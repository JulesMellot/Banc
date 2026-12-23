//! Reads one text of a property list, in XML or binary. Pure: the content
//! comes from a file anyone may have written, so every offset is checked and
//! anything unexpected gives nothing.

/// The text stored under `key` at the top of the list.
pub fn string(bytes: &[u8], key: &str) -> Option<String> {
    if bytes.starts_with(b"bplist00") {
        Binary::new(bytes)?.string(key)
    } else {
        xml_string(std::str::from_utf8(bytes).ok()?, key).map(str::to_owned)
    }
}

/// The `<string>` that follows `<key>name</key>`.
pub fn xml_string<'a>(xml: &'a str, key: &str) -> Option<&'a str> {
    let marker = format!("<key>{key}</key>");
    let after = &xml[xml.find(&marker)? + marker.len()..];
    let after = after.trim_start().strip_prefix("<string>")?;
    Some(after[..after.find("</string>")?].trim())
}

/// The binary format: objects, a table of their offsets, then 32 bytes that
/// say where the table is.
struct Binary<'a> {
    bytes: &'a [u8],
    /// Bytes of an offset in the table, and of a reference to an object.
    offset_size: usize,
    reference_size: usize,
    top: usize,
    table: usize,
}

impl<'a> Binary<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        let end = bytes.get(bytes.len().checked_sub(32)?..)?;
        Some(Self {
            bytes,
            offset_size: usize::from(*end.get(6)?),
            reference_size: usize::from(*end.get(7)?),
            top: number(end.get(16..24)?)?,
            table: number(end.get(24..32)?)?,
        })
    }

    fn slice(&self, at: usize, len: usize) -> Option<&'a [u8]> {
        self.bytes.get(at..at.checked_add(len)?)
    }

    /// The type of an object, how many things it holds, and where they start.
    fn object(&self, index: usize) -> Option<(u8, usize, usize)> {
        let entry = self
            .table
            .checked_add(index.checked_mul(self.offset_size)?)?;
        let at = number(self.slice(entry, self.offset_size)?)?;
        let marker = *self.bytes.get(at)?;
        let (kind, count) = (marker >> 4, usize::from(marker & 0x0f));
        if count < 15 {
            return Some((kind, count, at + 1));
        }
        // Too many for the marker: a whole number follows.
        let size = *self.bytes.get(at + 1)?;
        if !(0x10..=0x13).contains(&size) {
            return None;
        }
        let len = 1 << (size & 0x0f);
        Some((kind, number(self.slice(at + 2, len)?)?, at + 2 + len))
    }

    fn text(&self, index: usize) -> Option<String> {
        match self.object(index)? {
            (5, count, at) => String::from_utf8(self.slice(at, count)?.to_vec()).ok(),
            (6, count, at) => {
                let wide: Vec<u16> = self
                    .slice(at, count.checked_mul(2)?)?
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_be_bytes(*pair))
                    .collect();
                String::from_utf16(&wide).ok()
            }
            _ => None,
        }
    }

    fn string(&self, key: &str) -> Option<String> {
        let (13, count, at) = self.object(self.top)? else {
            return None;
        };
        let size = self.reference_size;
        let values = at.checked_add(count.checked_mul(size)?)?;
        // The keys, checked at once: a false count cannot make this long.
        let keys = self.slice(at, values - at)?;
        let position = keys
            .chunks_exact(size.max(1))
            .position(|key_at| number(key_at).and_then(|n| self.text(n)).as_deref() == Some(key))?;
        let value = values.checked_add(position.checked_mul(size)?)?;
        self.text(number(self.slice(value, size)?)?)
    }
}

fn number(bytes: &[u8]) -> Option<usize> {
    if bytes.is_empty() || bytes.len() > 8 {
        return None;
    }
    let value = bytes
        .iter()
        .fold(0u64, |value, byte| value << 8 | u64::from(*byte));
    usize::try_from(value).ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Written by Python's `plistlib`: `CFBundleName`, "Étalon";
    /// `CFBundleShortVersionString`, "2025.0.1"; and twenty other keys.
    pub(crate) const BINARY: &[u8] = include_bytes!("plist/test.bplist");

    #[test]
    fn xml() {
        let xml =
            b"<plist><dict>\n<key>A</key>\n  <string> one </string><key>B</key><true/></dict>";
        assert_eq!(string(xml, "A").as_deref(), Some("one"));
        assert_eq!(string(xml, "B"), None);
        assert_eq!(string(xml, "C"), None);
        assert_eq!(string(b"<key>A</key><string>cut", "A"), None);
        assert_eq!(string(b"\xff\xfe<", "A"), None);
    }

    #[test]
    fn binary() {
        let version = string(BINARY, "CFBundleShortVersionString");
        assert_eq!(version.as_deref(), Some("2025.0.1"));
        assert_eq!(string(BINARY, "CFBundleName").as_deref(), Some("Étalon"));
        assert_eq!(string(BINARY, "Number"), None, "not a text");
        assert_eq!(string(BINARY, "Nothing"), None);
    }

    #[test]
    fn a_damaged_binary_list_gives_nothing_and_never_panics() {
        for len in 0..BINARY.len() {
            let _ = string(&BINARY[..len], "CFBundleShortVersionString");
        }
        for at in 8..BINARY.len() {
            for value in [0x00, 0x0f, 0x7f, 0xd0, 0xdf, 0xff] {
                let mut bytes = BINARY.to_vec();
                bytes[at] = value;
                let _ = string(&bytes, "CFBundleShortVersionString");
            }
        }
    }
}

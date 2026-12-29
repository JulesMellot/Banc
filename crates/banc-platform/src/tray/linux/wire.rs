//! The part of the D-Bus wire format that a tray icon needs: messages, and
//! the few types of its two interfaces.

/// A message never needs more than this: the icon receives clicks and
/// questions about its menu.
const MAX_MESSAGE: usize = 1024 * 1024;
/// What comes before the header fields' content: fixed part and array length.
pub const FIXED: usize = 16;

pub const CALL: u8 = 1;
pub const REPLY: u8 = 2;
pub const ERROR: u8 = 3;
pub const SIGNAL: u8 = 4;

const NO_REPLY_EXPECTED: u8 = 1;
/// The bus must not start a program to answer.
const NO_AUTO_START: u8 = 2;

/// Writes values one after the other, each aligned as D-Bus wants. A body
/// starts on 8 bytes, so it can be written apart from its header.
#[derive(Default)]
pub struct Writer(Vec<u8>);

impl Writer {
    fn align(&mut self, to: usize) {
        self.0.resize(self.0.len().next_multiple_of(to), 0);
    }

    pub fn byte(&mut self, value: u8) {
        self.0.push(value);
    }

    pub fn u32(&mut self, value: u32) {
        self.align(4);
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn i32(&mut self, value: i32) {
        self.align(4);
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn bool(&mut self, value: bool) {
        self.u32(u32::from(value));
    }

    /// A string or an object path. D-Bus forbids a zero inside.
    pub fn str(&mut self, value: &str) {
        let value = value.replace('\0', "");
        self.u32(length(value.len()));
        self.0.extend_from_slice(value.as_bytes());
        self.0.push(0);
    }

    pub fn signature(&mut self, value: &str) {
        self.0.push(u8::try_from(value.len()).unwrap_or_default());
        self.0.extend_from_slice(value.as_bytes());
        self.0.push(0);
    }

    pub fn structure(&mut self) {
        self.align(8);
    }

    /// An array whose elements are aligned on `align` bytes.
    pub fn array(&mut self, align: usize, content: impl FnOnce(&mut Self)) {
        self.u32(0);
        let size = self.0.len() - 4;
        self.align(align);
        let start = self.0.len();
        content(self);
        let written = length(self.0.len() - start);
        self.0[size..size + 4].copy_from_slice(&written.to_le_bytes());
    }

    pub fn bytes(&mut self, value: &[u8]) {
        self.array(1, |w| w.0.extend_from_slice(value));
    }

    pub fn variant(&mut self, signature: &str, content: impl FnOnce(&mut Self)) {
        self.signature(signature);
        content(self);
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

fn length(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Reads values the way [`Writer`] writes them. `None`: not what was
/// expected.
pub struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    big: bool,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8], big: bool) -> Self {
        Self { data, at: 0, big }
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(count)?;
        let taken = self.data.get(self.at..end)?;
        self.at = end;
        Some(taken)
    }

    pub fn align(&mut self, to: usize) -> Option<()> {
        self.take(self.at.next_multiple_of(to) - self.at).map(drop)
    }

    pub fn byte(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.align(4)?;
        let bytes = self.take(4)?.try_into().ok()?;
        Some(if self.big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }

    pub fn i32(&mut self) -> Option<i32> {
        self.u32().map(u32::cast_signed)
    }

    pub fn str(&mut self) -> Option<&'a str> {
        let size = usize::try_from(self.u32()?).ok()?;
        self.text(size)
    }

    pub fn signature(&mut self) -> Option<&'a str> {
        let size = usize::from(self.byte()?);
        self.text(size)
    }

    fn text(&mut self, size: usize) -> Option<&'a str> {
        let text = self.take(size)?;
        self.take(1)?;
        std::str::from_utf8(text).ok()
    }

    /// Reads an array: `element` runs until its end.
    pub fn array(
        &mut self,
        align: usize,
        mut element: impl FnMut(&mut Self) -> Option<()>,
    ) -> Option<()> {
        let size = usize::try_from(self.u32()?).ok()?;
        self.align(align)?;
        let end = self.at.checked_add(size)?;
        if end > self.data.len() {
            return None;
        }
        while self.at < end {
            let before = self.at;
            element(self)?;
            if self.at == before {
                return None;
            }
        }
        (self.at == end).then_some(())
    }

    /// Passes over a value whose content does not matter.
    pub fn skip_variant(&mut self, depth: u8) -> Option<()> {
        let signature = self.signature()?;
        let rest = self.skip(signature.as_bytes(), depth)?;
        rest.is_empty().then_some(())
    }

    /// Passes over one value; answers what remains of the signature.
    fn skip<'s>(&mut self, signature: &'s [u8], depth: u8) -> Option<&'s [u8]> {
        let depth = depth.checked_sub(1)?;
        let (kind, mut rest) = signature.split_first()?;
        match kind {
            b'y' => drop(self.byte()?),
            b'n' | b'q' => {
                self.align(2)?;
                self.take(2)?;
            }
            b'b' | b'i' | b'u' | b'h' => drop(self.u32()?),
            b'x' | b't' | b'd' => {
                self.align(8)?;
                self.take(8)?;
            }
            b's' | b'o' => drop(self.str()?),
            b'g' => drop(self.signature()?),
            b'v' => self.skip_variant(depth)?,
            b'a' => {
                let align = match rest.first()? {
                    b'y' | b'g' | b'v' => 1,
                    b'n' | b'q' => 2,
                    b'x' | b't' | b'd' | b'(' | b'{' => 8,
                    _ => 4,
                };
                let size = usize::try_from(self.u32()?).ok()?;
                self.align(align)?;
                self.take(size)?;
                rest = after_type(rest)?;
            }
            b'(' => {
                self.align(8)?;
                while *rest.first()? != b')' {
                    rest = self.skip(rest, depth)?;
                }
                rest = rest.get(1..)?;
            }
            _ => return None,
        }
        Some(rest)
    }
}

/// The signature after its first complete type.
fn after_type(signature: &[u8]) -> Option<&[u8]> {
    let mut open = 0_usize;
    for (index, kind) in signature.iter().enumerate() {
        match kind {
            b'(' | b'{' => open += 1,
            b')' | b'}' => open = open.checked_sub(1)?,
            b'a' => continue,
            _ => {}
        }
        if open == 0 {
            return signature.get(index + 1..);
        }
    }
    None
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    pub kind: u8,
    pub flags: u8,
    pub serial: u32,
    pub reply_to: u32,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub error: String,
    pub destination: String,
    pub sender: String,
    pub signature: String,
    pub body: Vec<u8>,
    pub big: bool,
}

impl Message {
    pub fn call(destination: &str, path: &str, interface: &str, member: &str) -> Self {
        Self {
            kind: CALL,
            flags: NO_AUTO_START,
            path: path.to_owned(),
            interface: interface.to_owned(),
            member: member.to_owned(),
            destination: destination.to_owned(),
            ..Self::default()
        }
    }

    pub fn signal(path: &str, interface: &str, member: &str) -> Self {
        Self {
            kind: SIGNAL,
            flags: NO_REPLY_EXPECTED,
            path: path.to_owned(),
            interface: interface.to_owned(),
            member: member.to_owned(),
            ..Self::default()
        }
    }

    /// The answer to this call.
    pub fn reply(&self) -> Self {
        Self {
            kind: REPLY,
            flags: NO_REPLY_EXPECTED,
            reply_to: self.serial,
            destination: self.sender.clone(),
            ..Self::default()
        }
    }

    pub fn refusal(&self, error: &str) -> Self {
        Self {
            kind: ERROR,
            error: error.to_owned(),
            ..self.reply()
        }
    }

    pub fn wants_reply(&self) -> bool {
        self.kind == CALL && self.flags & NO_REPLY_EXPECTED == 0
    }

    pub fn with(mut self, signature: &str, content: impl FnOnce(&mut Writer)) -> Self {
        let mut body = Writer::default();
        content(&mut body);
        self.signature = signature.to_owned();
        self.body = body.into_bytes();
        self
    }

    pub fn args(&self) -> Reader<'_> {
        Reader::new(&self.body, self.big)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.byte(b'l');
        out.byte(self.kind);
        out.byte(self.flags);
        out.byte(1);
        out.u32(length(self.body.len()));
        out.u32(self.serial);
        out.array(8, |w| {
            for (code, kind, value) in [
                (1, "o", &self.path),
                (2, "s", &self.interface),
                (3, "s", &self.member),
                (4, "s", &self.error),
                (6, "s", &self.destination),
            ] {
                if !value.is_empty() {
                    w.structure();
                    w.byte(code);
                    w.variant(kind, |w| w.str(value));
                }
            }
            if self.reply_to != 0 {
                w.structure();
                w.byte(5);
                w.variant("u", |w| w.u32(self.reply_to));
            }
            if !self.signature.is_empty() {
                w.structure();
                w.byte(8);
                w.variant("g", |w| w.signature(&self.signature));
            }
        });
        out.structure();
        let mut bytes = out.into_bytes();
        bytes.extend_from_slice(&self.body);
        bytes
    }

    /// The size of the whole message, from its first [`FIXED`] bytes.
    pub fn size(start: &[u8]) -> Option<usize> {
        let big = is_big(*start.first()?)?;
        let mut reader = Reader::new(start, big);
        reader.take(4)?;
        let body = usize::try_from(reader.u32()?).ok()?;
        reader.u32()?;
        let fields = usize::try_from(reader.u32()?).ok()?;
        let size = FIXED
            .checked_add(fields)?
            .checked_next_multiple_of(8)?
            .checked_add(body)?;
        (size <= MAX_MESSAGE).then_some(size)
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        let big = is_big(*data.first()?)?;
        let mut reader = Reader::new(data, big);
        reader.byte()?;
        let mut message = Self {
            kind: reader.byte()?,
            flags: reader.byte()?,
            big,
            ..Self::default()
        };
        reader.byte()?;
        reader.u32()?;
        message.serial = reader.u32()?;
        reader.array(8, |r| {
            r.align(8)?;
            let code = r.byte()?;
            let slot = match code {
                1 => &mut message.path,
                2 => &mut message.interface,
                3 => &mut message.member,
                4 => &mut message.error,
                6 => &mut message.destination,
                7 => &mut message.sender,
                5 => {
                    (r.signature()? == "u").then_some(())?;
                    message.reply_to = r.u32()?;
                    return Some(());
                }
                8 => {
                    (r.signature()? == "g").then_some(())?;
                    message.signature = r.signature()?.to_owned();
                    return Some(());
                }
                _ => return r.skip_variant(8),
            };
            matches!(r.signature()?, "s" | "o").then_some(())?;
            *slot = r.str()?.to_owned();
            Some(())
        })?;
        reader.align(8)?;
        message.body = data.get(reader.at..)?.to_vec();
        Some(message)
    }
}

fn is_big(mark: u8) -> Option<bool> {
    match mark {
        b'l' => Some(false),
        b'B' => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_round_trips() {
        let mut call = Message::call(":1.7", "/MenuBar", "com.canonical.dbusmenu", "Event").with(
            "isvu",
            |w| {
                w.i32(-3);
                w.str("clicked é");
                w.variant("i", |w| w.i32(0));
                w.u32(7);
            },
        );
        call.serial = 9;
        let bytes = call.encode();
        assert_eq!(Message::size(&bytes[..FIXED]), Some(bytes.len()));
        let read = Message::decode(&bytes).unwrap();
        assert_eq!(read, call);
        let mut args = read.args();
        assert_eq!(args.i32(), Some(-3));
        assert_eq!(args.str(), Some("clicked é"));
        assert_eq!(args.skip_variant(4), Some(()));
        assert_eq!(args.u32(), Some(7));
        assert_eq!(args.u32(), None);
    }

    /// `Hello`, as the specification lays it out.
    #[test]
    fn the_layout_is_the_one_of_the_specification() {
        let mut hello = Message::call("a.b", "/", "", "Hello");
        hello.flags = 0;
        hello.serial = 1;
        let expected: &[u8] = b"l\x01\x00\x01\x00\x00\x00\x00\x01\x00\x00\x00\x2c\x00\x00\x00\
            \x01\x01o\x00\x01\x00\x00\x00/\x00\x00\x00\x00\x00\x00\x00\
            \x03\x01s\x00\x05\x00\x00\x00Hello\x00\x00\x00\
            \x06\x01s\x00\x03\x00\x00\x00a.b\x00\x00\x00\x00\x00";
        assert_eq!(hello.encode(), expected);
    }

    #[test]
    fn the_other_byte_order_is_read() {
        let bytes =
            b"B\x04\x01\x01\x00\x00\x00\x04\x00\x00\x00\x05\x00\x00\x00\x00\x00\x00\x00\x2a";
        assert_eq!(Message::size(&bytes[..FIXED]), Some(20));
        let read = Message::decode(bytes).unwrap();
        assert_eq!((read.kind, read.serial), (SIGNAL, 5));
        assert_eq!(read.args().u32(), Some(42));
    }

    #[test]
    fn truncated_or_absurd_messages_are_refused() {
        let message = Message::signal("/a", "b.c", "D").with("s", |w| w.str("text"));
        let bytes = message.encode();
        for end in 0..bytes.len() - message.body.len() {
            assert_eq!(Message::decode(&bytes[..end]), None, "{end}");
        }
        let mut huge = bytes;
        huge[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Message::size(&huge[..FIXED]), None);
        assert_eq!(Message::size(b"xxxxxxxxxxxxxxxx"), None);
    }

    #[test]
    fn unknown_values_are_passed_over() {
        let mut writer = Writer::default();
        writer.variant("a{sv}", |w| {
            w.array(8, |w| {
                w.structure();
                w.str("key");
                w.variant("(yas)", |w| {
                    w.structure();
                    w.byte(1);
                    w.array(4, |w| w.str("x"));
                });
            });
        });
        writer.variant("(ya{sv}s)", |w| {
            w.structure();
            w.byte(1);
            w.array(8, |_| {});
            w.str("end");
        });
        writer.u32(77);
        let bytes = writer.into_bytes();
        let mut reader = Reader::new(&bytes, false);
        assert_eq!(reader.skip_variant(8), Some(()));
        assert_eq!(reader.skip_variant(8), Some(()));
        assert_eq!(reader.u32(), Some(77));
        // Nested without end: refused, not followed.
        let nested = b"\x01v\x00".repeat(50);
        assert_eq!(Reader::new(&nested, false).skip_variant(8), None);
    }
}

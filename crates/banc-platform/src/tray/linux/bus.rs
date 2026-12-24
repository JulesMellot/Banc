//! A connection to the bus of the user's session.

use std::ffi::OsString;
use std::io::{Error, ErrorKind, Result};
use std::path::PathBuf;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use super::wire::{Message, ERROR, FIXED, REPLY};

pub const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";
/// The bus answers at once, or something is wrong with it.
const LIMIT: Duration = Duration::from_secs(10);

/// Where the bus of this session listens. Several addresses are allowed: the
/// first that names a socket counts.
pub fn address(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let listed = env("DBUS_SESSION_BUS_ADDRESS").and_then(|value| value.into_string().ok());
    let named = listed
        .iter()
        .flat_map(|list| list.split(';'))
        .find_map(|one| {
            let options = one.strip_prefix("unix:")?;
            options
                .split(',')
                .find_map(|option| match option.split_once('=')? {
                    ("path", path) => Some(PathBuf::from(unescape(path)?)),
                    // An abstract socket: a name that starts with a zero.
                    ("abstract", name) => Some(PathBuf::from(format!("\0{}", unescape(name)?))),
                    _ => None,
                })
        });
    named.or_else(|| {
        let dir = env("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty())?;
        Some(PathBuf::from(dir).join("bus"))
    })
}

/// `%20` and the like.
fn unescape(text: &str) -> Option<String> {
    let mut parts = text.split('%');
    let mut bytes = parts.next()?.as_bytes().to_vec();
    for part in parts {
        bytes.push(u8::from_str_radix(part.get(..2)?, 16).ok()?);
        bytes.extend_from_slice(part.get(2..)?.as_bytes());
    }
    String::from_utf8(bytes).ok()
}

pub struct Bus {
    stream: UnixStream,
    serial: u32,
    /// Received and not read yet: reading may stop anywhere.
    buffer: Vec<u8>,
    /// Arrived while an answer was awaited.
    waiting: Vec<Message>,
}

impl Bus {
    /// Connects, and says who this is.
    pub async fn connect(socket: &std::path::Path) -> Result<Self> {
        tokio::time::timeout(LIMIT, async {
            let mut stream = UnixStream::connect(socket).await?;
            let uid = rustix::process::getuid().as_raw().to_string();
            let hex: String = uid.bytes().map(|byte| format!("{byte:02x}")).collect();
            stream
                .write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())
                .await?;
            let mut line = Vec::new();
            while !line.ends_with(b"\r\n") {
                if line.len() > 512 {
                    return Err(broken());
                }
                line.push(stream.read_u8().await?);
            }
            if !line.starts_with(b"OK ") {
                return Err(ErrorKind::PermissionDenied.into());
            }
            stream.write_all(b"BEGIN\r\n").await?;
            let mut bus = Self {
                stream,
                serial: 0,
                buffer: Vec::new(),
                waiting: Vec::new(),
            };
            bus.ask(Message::call(BUS, BUS_PATH, BUS, "Hello")).await?;
            Ok(bus)
        })
        .await?
    }

    pub async fn send(&mut self, mut message: Message) -> Result<u32> {
        self.serial = self.serial.checked_add(1).unwrap_or(1);
        message.serial = self.serial;
        tokio::time::timeout(LIMIT, self.stream.write_all(&message.encode())).await??;
        Ok(self.serial)
    }

    /// Sends a call and waits for its answer, which may be a refusal.
    pub async fn ask(&mut self, message: Message) -> Result<Message> {
        let serial = self.send(message).await?;
        tokio::time::timeout(LIMIT, async {
            loop {
                let message = self.receive().await?;
                if matches!(message.kind, REPLY | ERROR) && message.reply_to == serial {
                    return Ok(message);
                }
                self.waiting.push(message);
            }
        })
        .await?
    }

    pub async fn request_name(&mut self, name: &str) -> Result<()> {
        let call = Message::call(BUS, BUS_PATH, BUS, "RequestName");
        self.ask(call.with("su", |w| {
            w.str(name);
            w.u32(0);
        }))
        .await
        .map(drop)
    }

    /// Asks to hear when `name` starts, stops or changes hands.
    pub async fn watch_name(&mut self, name: &str) -> Result<()> {
        let rule = format!(
            "type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{name}'"
        );
        let call = Message::call(BUS, BUS_PATH, BUS, "AddMatch");
        self.ask(call.with("s", |w| w.str(&rule))).await.map(drop)
    }

    /// The next message. May be cancelled: nothing is lost.
    pub async fn next(&mut self) -> Result<Message> {
        if self.waiting.is_empty() {
            self.receive().await
        } else {
            Ok(self.waiting.remove(0))
        }
    }

    async fn receive(&mut self) -> Result<Message> {
        loop {
            let size = match self.buffer.get(..FIXED) {
                Some(start) => Some(Message::size(start).ok_or_else(broken)?),
                None => None,
            };
            if let Some(size) = size.filter(|size| *size <= self.buffer.len()) {
                let message = Message::decode(&self.buffer[..size]).ok_or_else(broken)?;
                self.buffer.drain(..size);
                // One long message must not cost its memory for ever.
                self.buffer.shrink_to(4096);
                return Ok(message);
            }
            if self.stream.read_buf(&mut self.buffer).await? == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
        }
    }
}

fn broken() -> Error {
    Error::new(ErrorKind::InvalidData, "not a D-Bus message")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(address: Option<&str>, runtime: Option<&str>) -> Option<PathBuf> {
        super::address(|name| {
            let value = match name {
                "DBUS_SESSION_BUS_ADDRESS" => address,
                _ => runtime,
            };
            value.map(OsString::from)
        })
    }

    #[test]
    fn addresses() {
        let run = Some("/run/user/1000");
        let bus = |path: &str| Some(PathBuf::from(path));
        assert_eq!(found(Some("unix:path=/tmp/b,guid=1"), run), bus("/tmp/b"));
        assert_eq!(found(Some("unix:guid=1,path=/a%20b"), None), bus("/a b"));
        assert_eq!(found(Some("unix:abstract=/tmp/x"), None), bus("\0/tmp/x"));
        assert_eq!(found(Some("tcp:host=a;unix:path=/b"), None), bus("/b"));
        assert_eq!(found(None, run), bus("/run/user/1000/bus"));
        assert_eq!(found(Some("autolaunch:"), run), bus("/run/user/1000/bus"));
        assert_eq!(found(None, None), None);
        assert_eq!(found(Some("unix:path=/a%2"), None), None);
    }
}

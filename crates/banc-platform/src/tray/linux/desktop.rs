//! A desktop that shows icons, for the tests and `cargo xtask idle-bench`:
//! nothing of it is in the programs of a workstation.

use std::io::{Error, Result};
use std::path::Path;

use super::bus::Bus;
use super::wire::{Message, Writer, CALL, REPLY};
use super::WATCHER;

pub struct Desktop {
    pub(super) bus: Bus,
    /// The name of the icon on the bus.
    pub icon: String,
}

impl Desktop {
    /// Takes the place of the desktop, and waits for an icon.
    pub async fn start(socket: &Path) -> Result<Self> {
        let mut bus = Bus::connect(socket).await?;
        bus.request_name(WATCHER).await?;
        loop {
            let message = bus.next().await?;
            if message.kind == CALL && message.member == "RegisterStatusNotifierItem" {
                let icon = message.args().str().unwrap_or_default().to_owned();
                bus.send(message.reply()).await?;
                return Ok(Self { bus, icon });
            }
        }
    }

    /// Reads the icon and its menu, as a desktop does when it shows them.
    pub async fn show(&mut self) -> Result<()> {
        let all = Message::call(
            &self.icon,
            "/StatusNotifierItem",
            "org.freedesktop.DBus.Properties",
            "GetAll",
        );
        self.ask(all.with("s", |w| w.str(super::item::ITEM)))
            .await?;
        self.menu("GetLayout", "iias", |w| {
            w.i32(0);
            w.i32(-1);
            w.array(4, |_| {});
        })
        .await
    }

    /// Clicks on an entry of the menu.
    pub async fn click(&mut self, entry: i32) -> Result<()> {
        self.menu("Event", "isvu", |w| {
            w.i32(entry);
            w.str("clicked");
            w.variant("i", |w| w.i32(0));
            w.u32(0);
        })
        .await
    }

    /// Stays there until the bus ends.
    pub async fn stay(mut self) -> Result<()> {
        loop {
            self.bus.next().await?;
        }
    }

    async fn menu(
        &mut self,
        member: &str,
        signature: &str,
        args: impl FnOnce(&mut Writer),
    ) -> Result<()> {
        let call = Message::call(&self.icon, "/MenuBar", "com.canonical.dbusmenu", member);
        self.ask(call.with(signature, args)).await
    }

    async fn ask(&mut self, call: Message) -> Result<()> {
        let answer = self.bus.ask(call).await?;
        if answer.kind == REPLY {
            Ok(())
        } else {
            Err(Error::other(answer.error))
        }
    }
}

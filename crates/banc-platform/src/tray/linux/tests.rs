//! The icon against a real bus (`dbus-daemon`, private to the test) and a
//! desktop played by the test. `dbus-send` reads the answers too: it does not
//! share our idea of the format.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;

use super::*;

const SOON: Duration = Duration::from_secs(10);

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn start_bus(socket: &Path) -> Daemon {
    let _ = std::fs::remove_file(socket);
    let child = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--nopidfile"])
        .arg(format!("--address=unix:path={}", socket.display()))
        .stderr(Stdio::null())
        .spawn()
        .expect("this test needs dbus-daemon (package dbus)");
    let daemon = Daemon(child);
    until(|| socket.exists()).await;
    daemon
}

async fn until(done: impl Fn() -> bool) {
    tokio::time::timeout(SOON, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("nothing happened");
}

/// Starts the desktop, once the icon has come to it.
async fn desktop(socket: &Path) -> Desktop {
    tokio::time::timeout(SOON, Desktop::start(socket))
        .await
        .expect("the icon did not come")
        .unwrap()
}

async fn dbus_send(socket: &Path, icon: &str, path: &str, call: &[&str]) -> String {
    let mut command = Command::new("dbus-send");
    command
        .arg(format!("--bus=unix:path={}", socket.display()))
        .args(["--print-reply", "--type=method_call"])
        .arg(format!("--dest={icon}"))
        .arg(path)
        .args(call);
    let output = tokio::task::spawn_blocking(move || command.output().unwrap())
        .await
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn tray() -> Tray {
    Tray {
        icon_rgba: vec![9; 32 * 32 * 4],
        mask_rgba: Vec::new(),
        icon_size: 32,
        open_label: "Ouvrir Banc".to_owned(),
        quit_label: "Quitter".to_owned(),
    }
}

#[tokio::test]
async fn the_icon_survives_its_desktop() {
    let tmp = tempfile::tempdir().unwrap();
    let socket = tmp.path().join("bus");
    let line = Rc::new(RefCell::new("Connecté".to_owned()));
    let (asked, looked, opened) = <(Rc<Cell<u32>>, Rc<Cell<u32>>, Rc<Cell<u32>>)>::default();
    let count = |cell: &Rc<Cell<u32>>| {
        let cell = Rc::clone(cell);
        move || cell.set(cell.get() + 1)
    };
    let interval = Duration::from_millis(100);
    let (ask, look) = (count(&asked), count(&looked));
    let (said, address) = (Rc::clone(&line), socket.clone());
    let status = move || {
        ask();
        let line = said.borrow().clone();
        async move {
            TrayStatus {
                line,
                notice: None,
                labels: None,
            }
        }
    };
    let find = move || {
        look();
        Some(address.clone())
    };
    let icon = show(tray(), interval, status, count(&opened), find);

    let scene = async {
        // No bus at all: the rest goes on, and nothing spins.
        until(|| asked.get() >= 5).await;
        assert!(looked.get() <= asked.get() + 1, "looks once per refresh");

        // A bus without a desktop, as GNOME without its extension.
        let bus = start_bus(&socket).await;
        let before = asked.get();
        until(|| asked.get() >= before + 5).await;
        let connected = looked.get();
        until(|| asked.get() >= before + 8).await;
        assert_eq!(looked.get(), connected, "one connection is enough");

        // The desktop starts, reads the icon, and is clicked.
        let mut first = desktop(&socket).await;
        let owner = first.icon.clone();
        let look = dbus_send(
            &socket,
            &owner,
            "/StatusNotifierItem",
            &[
                "org.freedesktop.DBus.Properties.GetAll",
                "string:org.kde.StatusNotifierItem",
            ],
        )
        .await;
        for expected in [
            "ApplicationStatus",
            "object path \"/MenuBar\"",
            "Connecté",
            "int32 32",
        ] {
            assert!(look.contains(expected), "{expected}: {look}");
        }
        let layout = [
            "com.canonical.dbusmenu.GetLayout",
            "int32:0",
            "int32:-1",
            "array:string:",
        ];
        let menu = dbus_send(&socket, &owner, "/MenuBar", &layout).await;
        for expected in ["Ouvrir Banc", "Quitter", "separator", "Connecté"] {
            assert!(menu.contains(expected), "{expected}: {menu}");
        }
        first.show().await.unwrap();
        first.click(3).await.unwrap();
        until(|| opened.get() == 1).await;

        // A new state is told to the desktop.
        let rule = Message::call(BUS, "/org/freedesktop/DBus", BUS, "AddMatch");
        let rule = rule.with("s", |w| w.str("type='signal',member='LayoutUpdated'"));
        first.bus.ask(rule).await.unwrap();
        *line.borrow_mut() = "Hors ligne".to_owned();
        tokio::time::timeout(SOON, async {
            while first.bus.next().await.unwrap().member != "LayoutUpdated" {}
        })
        .await
        .unwrap();
        let menu = dbus_send(&socket, &owner, "/MenuBar", &layout).await;
        assert!(menu.contains("Hors ligne"), "{menu}");

        // The desktop restarts: the icon comes back.
        drop(first);
        let second = desktop(&socket).await;
        assert_eq!(second.icon, owner);

        // The bus dies, then another one starts at the same place.
        drop((second, bus));
        let (before, tried) = (asked.get(), looked.get());
        until(|| asked.get() >= before + 5).await;
        assert!(
            looked.get() - tried <= asked.get() - before + 1,
            "does not spin"
        );
        let _bus = start_bus(&socket).await;
        let mut third = desktop(&socket).await;
        third.click(4).await.unwrap();
        third
    };
    let (ended, _desktop) =
        tokio::time::timeout(Duration::from_secs(50), async { tokio::join!(icon, scene) })
            .await
            .expect("the icon did not stop on Quitter");
    ended.unwrap();
    assert_eq!(opened.get(), 1);
}

#[test]
fn only_a_watcher_that_starts_counts() {
    let changed = |name: &str, new: &str| {
        Message::signal("/", BUS, "NameOwnerChanged").with("sss", |w| {
            w.str(name);
            w.str("");
            w.str(new);
        })
    };
    assert!(host_started(&changed(WATCHER, ":1.4")));
    assert!(!host_started(&changed(WATCHER, "")), "it stopped");
    assert!(!host_started(&changed("org.other", ":1.4")));
    assert!(!host_started(&Message::signal(
        "/",
        BUS,
        "NameOwnerChanged"
    )));
}

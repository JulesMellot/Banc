//! What the icon answers on the bus: its look
//! (`org.kde.StatusNotifierItem`) and its menu (`com.canonical.dbusmenu`),
//! the pair that KDE, Xfce, Cinnamon and the AppIndicator extension of GNOME
//! read. Pure: a call in, an answer out.

use super::super::{Tray, TrayStatus};
use super::wire::{Message, Writer};

pub const ITEM: &str = "org.kde.StatusNotifierItem";
pub const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const MENU_PATH: &str = "/MenuBar";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const UNKNOWN_METHOD: &str = "org.freedesktop.DBus.Error.UnknownMethod";
const UNKNOWN_PROPERTY: &str = "org.freedesktop.DBus.Error.UnknownProperty";
const INVALID: &str = "org.freedesktop.DBus.Error.InvalidArgs";

const ROOT: i32 = 0;
const LINE: i32 = 1;
const SEPARATOR: i32 = 2;
const OPEN: i32 = 3;
const QUIT: i32 = 4;
const ENTRIES: [i32; 4] = [LINE, SEPARATOR, OPEN, QUIT];

/// What the person asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Open,
    Quit,
}

pub struct Item {
    /// Pixels as the interface wants them: ARGB, big endian.
    pixels: Vec<u8>,
    size: i32,
    open_label: String,
    quit_label: String,
    status: TrayStatus,
    revision: u32,
}

impl Item {
    pub fn new(tray: Tray) -> Self {
        let argb = |rgba: &[u8]| match rgba {
            [r, g, b, a] => [*a, *r, *g, *b],
            _ => [0; 4],
        };
        Self {
            pixels: tray.icon_rgba.chunks(4).flat_map(argb).collect(),
            size: i32::try_from(tray.icon_size).unwrap_or_default(),
            open_label: tray.open_label,
            quit_label: tray.quit_label,
            status: TrayStatus {
                line: "…".to_owned(),
                notice: None,
                labels: None,
            },
            revision: 1,
        }
    }

    /// Takes the new state. Answers what to announce: nothing if it is the
    /// same.
    pub fn update(&mut self, status: TrayStatus) -> Vec<Message> {
        if status == self.status {
            return Vec::new();
        }
        if let Some((open, quit)) = &status.labels {
            self.open_label.clone_from(open);
            self.quit_label.clone_from(quit);
        }
        self.status = status;
        self.revision = self.revision.wrapping_add(1);
        vec![
            Message::signal(ITEM_PATH, ITEM, "NewToolTip"),
            Message::signal(ITEM_PATH, ITEM, "XAyatanaNewLabel").with("ss", |w| {
                w.str(self.badge());
                w.str("");
            }),
            Message::signal(MENU_PATH, MENU, "ItemsPropertiesUpdated").with(
                "a(ia{sv})a(ias)",
                |w| {
                    w.array(8, |w| {
                        for id in [LINE, OPEN, QUIT] {
                            self.described(w, id);
                        }
                    });
                    w.array(8, |_| {});
                },
            ),
            Message::signal(MENU_PATH, MENU, "LayoutUpdated").with("ui", |w| {
                w.u32(self.revision);
                w.i32(ROOT);
            }),
        ]
    }

    fn badge(&self) -> &str {
        self.status.notice.as_deref().unwrap_or_default()
    }

    /// Answers a call, and says what the person asked for.
    pub fn answer(&self, call: &Message) -> (Message, Option<Action>) {
        let known = matches!(call.path.as_str(), ITEM_PATH | MENU_PATH);
        let answer = match (call.interface.as_str(), call.member.as_str()) {
            ("org.freedesktop.DBus.Peer", "Ping") => Ok((call.reply(), None)),
            ("org.freedesktop.DBus.Introspectable", "Introspect") => {
                let text = introspection(&call.path);
                Ok((call.reply().with("s", |w| w.str(&text)), None))
            }
            (PROPERTIES, member) if known => self.properties(call, member),
            (ITEM | "", "Activate") if call.path == ITEM_PATH => {
                Ok((call.reply(), Some(Action::Open)))
            }
            (ITEM | "", "SecondaryActivate" | "ContextMenu" | "Scroll")
                if call.path == ITEM_PATH =>
            {
                Ok((call.reply(), None))
            }
            (MENU | "", member) if call.path == MENU_PATH => self.menu(call, member),
            _ => Err(UNKNOWN_METHOD),
        };
        answer.unwrap_or_else(|error| (call.refusal(error), None))
    }

    fn properties(&self, call: &Message, member: &str) -> Answer {
        let mut args = call.args();
        let interface = args.str().ok_or(INVALID)?;
        let names = match interface {
            ITEM if call.path == ITEM_PATH => ITEM_PROPERTIES,
            MENU if call.path == MENU_PATH => MENU_PROPERTIES,
            _ => &[],
        };
        let answer = match member {
            "Get" => {
                let name = args.str().ok_or(INVALID)?;
                if !names.contains(&name) {
                    return Err(UNKNOWN_PROPERTY);
                }
                call.reply()
                    .with("v", |w| self.property(w, interface, name))
            }
            "GetAll" => call.reply().with("a{sv}", |w| {
                w.array(8, |w| {
                    for name in names {
                        w.structure();
                        w.str(name);
                        self.property(w, interface, name);
                    }
                });
            }),
            _ => return Err(UNKNOWN_METHOD),
        };
        Ok((answer, None))
    }

    fn property(&self, w: &mut Writer, interface: &str, name: &str) {
        match name {
            "Status" if interface == MENU => text(w, "normal"),
            "Category" => text(w, "ApplicationStatus"),
            "Id" => text(w, "banc"),
            "Title" => text(w, "Banc"),
            // Never "NeedsAttention": some hosts then want another icon.
            "Status" => text(w, "Active"),
            "WindowId" => w.variant("i", |w| w.i32(0)),
            "IconPixmap" => w.variant("a(iiay)", |w| {
                w.array(8, |w| {
                    w.structure();
                    w.i32(self.size);
                    w.i32(self.size);
                    w.bytes(&self.pixels);
                });
            }),
            "ToolTip" => w.variant("(sa(iiay)ss)", |w| {
                w.structure();
                w.str("");
                w.array(8, |_| {});
                w.str("Banc");
                w.str(&self.status.line);
            }),
            // A click shows the menu, as on macOS and Windows.
            "ItemIsMenu" => w.variant("b", |w| w.bool(true)),
            "Menu" => w.variant("o", |w| w.str(MENU_PATH)),
            // Next to the icon, where the host has room for a text.
            "XAyatanaLabel" => text(w, self.badge()),
            "Version" => w.variant("u", |w| w.u32(3)),
            "TextDirection" => text(w, "ltr"),
            _ => text(w, ""),
        }
    }

    fn menu(&self, call: &Message, member: &str) -> Answer {
        let mut args = call.args();
        let mut action = None;
        let answer = match member {
            "GetLayout" => {
                let parent = args.i32().ok_or(INVALID)?;
                let depth = args.i32().ok_or(INVALID)?;
                if parent != ROOT && !ENTRIES.contains(&parent) {
                    return Err(INVALID);
                }
                call.reply().with("u(ia{sv}av)", |w| {
                    w.u32(self.revision);
                    self.node(w, parent, depth != 0);
                })
            }
            "GetGroupProperties" => {
                let mut asked = Vec::new();
                args.array(4, |r| {
                    asked.push(r.i32()?);
                    Some(())
                })
                .ok_or(INVALID)?;
                call.reply().with("a(ia{sv})", |w| {
                    w.array(8, |w| {
                        // An empty list asks for everything.
                        for id in std::iter::once(ROOT).chain(ENTRIES) {
                            if asked.is_empty() || asked.contains(&id) {
                                self.described(w, id);
                            }
                        }
                    });
                })
            }
            "GetProperty" => {
                let id = args.i32().ok_or(INVALID)?;
                let name = args.str().ok_or(INVALID)?;
                let values = self.entry(id);
                let (_, value) = values
                    .iter()
                    .find(|(known, _)| *known == name)
                    .ok_or(UNKNOWN_PROPERTY)?;
                call.reply().with("v", |w| value.write(w))
            }
            "Event" => {
                let id = args.i32().ok_or(INVALID)?;
                action = self.clicked(id, args.str().ok_or(INVALID)?);
                call.reply()
            }
            "EventGroup" => {
                args.array(8, |r| {
                    r.align(8)?;
                    let id = r.i32()?;
                    let event = r.str()?;
                    action = action.or(self.clicked(id, event));
                    r.skip_variant(8)?;
                    r.u32().map(drop)
                })
                .ok_or(INVALID)?;
                call.reply().with("ai", |w| w.array(4, |_| {}))
            }
            "AboutToShow" => call.reply().with("b", |w| w.bool(false)),
            "AboutToShowGroup" => call.reply().with("aiai", |w| {
                w.array(4, |_| {});
                w.array(4, |_| {});
            }),
            _ => return Err(UNKNOWN_METHOD),
        };
        Ok((answer, action))
    }

    fn clicked(&self, id: i32, event: &str) -> Option<Action> {
        match id {
            _ if event != "clicked" => None,
            LINE if self.status.notice.is_some() => Some(Action::Open),
            OPEN => Some(Action::Open),
            QUIT => Some(Action::Quit),
            _ => None,
        }
    }

    fn entry(&self, id: i32) -> Vec<(&'static str, Value)> {
        let label = |text: &str| ("label", Value::Text(plain(text)));
        match id {
            ROOT => vec![("children-display", Value::Text("submenu".to_owned()))],
            LINE => vec![
                label(&self.status.line),
                ("enabled", Value::Flag(self.status.notice.is_some())),
            ],
            SEPARATOR => vec![("type", Value::Text("separator".to_owned()))],
            OPEN => vec![label(&self.open_label), ("enabled", Value::Flag(true))],
            QUIT => vec![label(&self.quit_label), ("enabled", Value::Flag(true))],
            _ => Vec::new(),
        }
    }

    /// An entry and its values, `(ia{sv})`.
    fn described(&self, w: &mut Writer, id: i32) {
        w.structure();
        w.i32(id);
        w.array(8, |w| {
            for (name, value) in self.entry(id) {
                w.structure();
                w.str(name);
                value.write(w);
            }
        });
    }

    /// An entry with those below it, `(ia{sv}av)`.
    fn node(&self, w: &mut Writer, id: i32, below: bool) {
        self.described(w, id);
        w.array(1, |w| {
            if id == ROOT && below {
                for entry in ENTRIES {
                    w.variant("(ia{sv}av)", |w| self.node(w, entry, false));
                }
            }
        });
    }
}

type Answer = Result<(Message, Option<Action>), &'static str>;

enum Value {
    Text(String),
    Flag(bool),
}

impl Value {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Text(value) => text(w, value),
            Self::Flag(value) => w.variant("b", |w| w.bool(*value)),
        }
    }
}

const ITEM_PROPERTIES: &[&str] = &[
    "Category",
    "Id",
    "Title",
    "Status",
    "WindowId",
    "IconName",
    "IconThemePath",
    "IconPixmap",
    "ToolTip",
    "ItemIsMenu",
    "Menu",
    "XAyatanaLabel",
    "XAyatanaLabelGuide",
];
const MENU_PROPERTIES: &[&str] = &["Version", "TextDirection", "Status"];

fn text(w: &mut Writer, value: &str) {
    w.variant("s", |w| w.str(value));
}

/// In a menu, `_` marks the letter of a shortcut. File names have some.
fn plain(label: &str) -> String {
    label.replace('_', "__")
}

fn introspection(path: &str) -> String {
    let content = match path {
        ITEM_PATH => {
            r#"<interface name="org.kde.StatusNotifierItem">
<property name="Category" type="s" access="read"/><property name="Id" type="s" access="read"/>
<property name="Title" type="s" access="read"/><property name="Status" type="s" access="read"/>
<property name="WindowId" type="i" access="read"/><property name="IconName" type="s" access="read"/>
<property name="IconThemePath" type="s" access="read"/><property name="IconPixmap" type="a(iiay)" access="read"/>
<property name="ToolTip" type="(sa(iiay)ss)" access="read"/><property name="ItemIsMenu" type="b" access="read"/>
<property name="Menu" type="o" access="read"/><property name="XAyatanaLabel" type="s" access="read"/>
<property name="XAyatanaLabelGuide" type="s" access="read"/>
<method name="Activate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="SecondaryActivate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="ContextMenu"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="Scroll"><arg name="delta" type="i" direction="in"/><arg name="orientation" type="s" direction="in"/></method>
<signal name="NewToolTip"/>
<signal name="XAyatanaNewLabel"><arg name="label" type="s"/><arg name="guide" type="s"/></signal>
</interface>"#
        }
        MENU_PATH => {
            r#"<interface name="com.canonical.dbusmenu">
<property name="Version" type="u" access="read"/><property name="TextDirection" type="s" access="read"/>
<property name="Status" type="s" access="read"/>
<method name="GetLayout"><arg name="parentId" type="i" direction="in"/><arg name="recursionDepth" type="i" direction="in"/>
<arg name="propertyNames" type="as" direction="in"/><arg name="revision" type="u" direction="out"/>
<arg name="layout" type="(ia{sv}av)" direction="out"/></method>
<method name="GetGroupProperties"><arg name="ids" type="ai" direction="in"/><arg name="propertyNames" type="as" direction="in"/>
<arg name="properties" type="a(ia{sv})" direction="out"/></method>
<method name="GetProperty"><arg name="id" type="i" direction="in"/><arg name="name" type="s" direction="in"/>
<arg name="value" type="v" direction="out"/></method>
<method name="Event"><arg name="id" type="i" direction="in"/><arg name="eventId" type="s" direction="in"/>
<arg name="data" type="v" direction="in"/><arg name="timestamp" type="u" direction="in"/></method>
<method name="EventGroup"><arg name="events" type="a(isvu)" direction="in"/><arg name="idErrors" type="ai" direction="out"/></method>
<method name="AboutToShow"><arg name="id" type="i" direction="in"/><arg name="needUpdate" type="b" direction="out"/></method>
<method name="AboutToShowGroup"><arg name="ids" type="ai" direction="in"/><arg name="updatesNeeded" type="ai" direction="out"/>
<arg name="idErrors" type="ai" direction="out"/></method>
<signal name="ItemsPropertiesUpdated"><arg name="updated" type="a(ia{sv})"/><arg name="removed" type="a(ias)"/></signal>
<signal name="LayoutUpdated"><arg name="revision" type="u"/><arg name="parent" type="i"/></signal>
</interface>"#
        }
        "/" => r#"<node name="StatusNotifierItem"/><node name="MenuBar"/>"#,
        _ => "",
    };
    format!(
        "<!DOCTYPE node PUBLIC \"-//freedesktop//DTD D-BUS Object Introspection 1.0//EN\" \
         \"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd\">\n<node>{content}</node>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(line: &str, notice: Option<&str>) -> Item {
        let mut item = Item::new(Tray {
            icon_rgba: vec![1, 2, 3, 4],
            mask_rgba: Vec::new(),
            icon_size: 1,
            open_label: "Ouvrir".to_owned(),
            quit_label: "Quitter".to_owned(),
        });
        item.update(TrayStatus {
            line: line.to_owned(),
            notice: notice.map(str::to_owned),
            labels: None,
        });
        item
    }

    fn click(item: &Item, id: i32, event: &str) -> Option<Action> {
        let call = Message::call("", MENU_PATH, MENU, "Event").with("isvu", |w| {
            w.i32(id);
            w.str(event);
            w.variant("s", |w| w.str(""));
            w.u32(0);
        });
        item.answer(&call).1
    }

    #[test]
    fn clicks_do_what_the_menu_says() {
        let quiet = item("Connecté", None);
        assert_eq!(click(&quiet, OPEN, "clicked"), Some(Action::Open));
        assert_eq!(click(&quiet, QUIT, "clicked"), Some(Action::Quit));
        assert_eq!(click(&quiet, LINE, "clicked"), None, "the line is off");
        assert_eq!(click(&quiet, OPEN, "hovered"), None);
        assert_eq!(click(&quiet, 99, "clicked"), None);
        let told = item("Installer la version 2…", Some("Mise à jour"));
        assert_eq!(click(&told, LINE, "clicked"), Some(Action::Open));
    }

    #[test]
    fn clicks_that_come_together_count_too() {
        let call = Message::call("", MENU_PATH, MENU, "EventGroup").with("a(isvu)", |w| {
            w.array(8, |w| {
                for (id, event) in [(OPEN, "hovered"), (QUIT, "clicked")] {
                    w.structure();
                    w.i32(id);
                    w.str(event);
                    w.variant("i", |w| w.i32(0));
                    w.u32(0);
                }
            });
        });
        let (answer, action) = item("a", None).answer(&call);
        assert_eq!(answer.signature, "ai");
        assert_eq!(action, Some(Action::Quit));
    }

    #[test]
    fn a_file_name_keeps_its_underscores() {
        let item = item("Deux versions de a_b.drt", Some("Conflit"));
        let call = Message::call("", MENU_PATH, MENU, "GetProperty").with("is", |w| {
            w.i32(LINE);
            w.str("label");
        });
        let (answer, _) = item.answer(&call);
        let mut args = answer.args();
        assert_eq!(args.signature(), Some("s"));
        assert_eq!(args.str(), Some("Deux versions de a__b.drt"));
    }

    #[test]
    fn the_same_state_is_not_announced_again() {
        let mut item = item("a", None);
        let same = item.status.clone();
        assert!(item.update(same).is_empty());
        let revision = item.revision;
        let told = item.update(TrayStatus::default());
        assert!(told.iter().any(|signal| signal.member == "LayoutUpdated"));
        assert_eq!(item.revision, revision + 1);
    }

    #[test]
    fn pixels_are_turned_around() {
        assert_eq!(item("a", None).pixels, [4, 1, 2, 3]);
    }

    #[test]
    fn what_is_not_understood_is_refused() {
        let item = item("a", None);
        for (path, interface, member, error) in [
            (MENU_PATH, MENU, "Nothing", UNKNOWN_METHOD),
            (MENU_PATH, MENU, "GetLayout", INVALID),
            (ITEM_PATH, MENU, "GetLayout", UNKNOWN_METHOD),
            ("/elsewhere", PROPERTIES, "GetAll", UNKNOWN_METHOD),
            (ITEM_PATH, PROPERTIES, "Get", INVALID),
        ] {
            let (answer, action) = item.answer(&Message::call("", path, interface, member));
            assert_eq!(answer.error, error, "{path} {member}");
            assert_eq!(action, None);
        }
    }
}

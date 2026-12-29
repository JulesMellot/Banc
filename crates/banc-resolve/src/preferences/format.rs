//! The two preference files, as text: what must change in them, or why they
//! are not what Banc expects. Nothing here touches the disk.
//!
//! The format is the one of `docs/prototypes/p1/preferences.md`. Resolve
//! does not document it, so any surprise in what Banc reads or changes is a
//! refusal. A line that is something else stays as it is, where it is: Resolve
//! writes some that are not settings, such as a path alone. Lines are bytes: a
//! path in them may not be UTF-8.

use std::collections::BTreeMap;

use banc_platform::volume::{UNIX_PATH, WINDOWS_PATH};

const FS: &str = "Site.1.FS.";
const FS_COUNT: &str = "Site.1.FS.Count";
const FILE_SYSTEM: &[u8] = b"IOFileSys";
const SCRIPTING: &str = "System.Scripting.Mode";
const VOLUMES: &str = "IoFs";
const VOLUMES_COUNT: &str = "IoFsNum";
const VOLUME_KINDS: &[&str] = &["Mount", "MappedMount", "DirectIO"];

/// The systems whose files are known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    MacOs,
    Windows,
}

impl System {
    pub fn of(os: &str) -> Option<Self> {
        match os {
            "macos" => Some(Self::MacOs),
            "windows" => Some(Self::Windows),
            _ => None,
        }
    }

    /// The Banc volume here, and its other form.
    fn paths(self) -> (&'static str, &'static str) {
        match self {
            Self::MacOs => (UNIX_PATH, WINDOWS_PATH),
            Self::Windows => (WINDOWS_PATH, UNIX_PATH),
        }
    }

    fn direct_io(self) -> &'static str {
        match self {
            Self::MacOs => "MacDIO",
            Self::Windows => "DIO",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    #[error("unexpected format: {0}")]
    Unknown(String),
    /// Another location already stands for the Banc volume of the other
    /// system. Resolve accepts one only, and a person chose this one.
    #[error("another location is already mapped to the Banc volume")]
    Conflict,
}

fn unknown<T>(what: impl Into<String>) -> Result<T, FormatError> {
    Err(FormatError::Unknown(what.into()))
}

/// `config.dat` with the Banc location and local scripting. Identical to
/// `content` when nothing is missing.
pub fn config(system: System, content: &[u8]) -> Result<Vec<u8>, FormatError> {
    let mut lines = Lines::parse(content)?;
    let count = lines.number(FS_COUNT)?;
    let scripting = lines.find(SCRIPTING)?;

    // The lines of each entry, by field.
    let mut entries: BTreeMap<usize, BTreeMap<String, usize>> = BTreeMap::new();
    for (index, key) in lines.keys() {
        let Some(rest) = key.strip_prefix(FS) else {
            continue;
        };
        if key == FS_COUNT {
            continue;
        }
        let Some((number, field)) = rest
            .split_once('.')
            .and_then(|(number, field)| Some((canonical(number)?, field)))
        else {
            return unknown(format!("key {key}"));
        };
        let fields = entries.entry(number).or_default();
        if fields.insert(field.to_owned(), index).is_some() {
            return unknown(format!("{key} is there twice"));
        }
    }
    check_numbers(FS_COUNT, count, entries.keys().copied())?;

    let (root, mapped) = system.paths();
    let with = |field: &str, path: &str| -> Vec<usize> {
        entries
            .iter()
            .filter(|(_, fields)| {
                fields
                    .get(field)
                    .is_some_and(|&line| same_path(lines.value(line), path))
            })
            .map(|(&number, _)| number)
            .collect()
    };
    let ours = one_place(&with("Root", root), &with("MappedRoot", mapped))?;

    // Values are set before lines are added, which moves the next ones.
    match ours {
        Some(number) => {
            let fields = &entries[&number];
            let is_folder = fields
                .get("Type")
                .is_some_and(|&line| lines.value(line) == FILE_SYSTEM);
            if !is_folder {
                return unknown(format!("type of entry {number}"));
            }
            set_scripting(&mut lines, scripting)?;
            let key = format!("{FS}{number}.MappedRoot");
            lines.set_paths(fields["Root"], root, fields.get("MappedRoot"), &key, mapped)?;
        }
        None => {
            // The new entry looks like the first real folder of the list.
            let Some(model) = entries.values().find(|fields| {
                fields
                    .get("Type")
                    .is_some_and(|&line| lines.value(line) == FILE_SYSTEM)
            }) else {
                return unknown("no folder to take as a model");
            };
            let known = [
                "Type",
                "Root",
                "MappedRoot",
                system.direct_io(),
                "BrightClip",
            ];
            if let Some(field) = model.keys().find(|field| !known.contains(&field.as_str())) {
                return unknown(format!("field {field}"));
            }
            if let Some(field) = known
                .iter()
                .find(|field| **field != "MappedRoot" && !model.contains_key(**field))
            {
                return unknown(format!("no field {field}"));
            }
            let number = count + 1;
            let mut fields: Vec<(&str, usize)> = model
                .iter()
                .filter(|(field, _)| *field != "MappedRoot")
                .map(|(field, &line)| (field.as_str(), line))
                .collect();
            fields.sort_by_key(|&(_, line)| line);
            let mut block = Vec::new();
            for (field, line) in fields {
                let key = format!("{FS}{number}.{field}");
                if field == "Root" {
                    block.push(setting(&key, root.as_bytes()));
                    let key = format!("{FS}{number}.MappedRoot");
                    block.push(setting(&key, mapped.as_bytes()));
                } else {
                    block.push(setting(&key, lines.value(line)));
                }
            }
            let last = entries.values().flat_map(BTreeMap::values).max().copied();
            let count_line = lines.find(FS_COUNT)?;
            set_scripting(&mut lines, scripting)?;
            if let Some(line) = count_line {
                lines.set(line, number.to_string().as_bytes());
            }
            lines.insert_after(last, block)?;
        }
    }
    if scripting.is_none() {
        let last = lines
            .keys()
            .filter(|(_, key)| key.starts_with("System."))
            .map(|(index, _)| index)
            .last();
        lines.insert_after(last, vec![setting(SCRIPTING, b"1")])?;
    }
    Ok(lines.into_bytes())
}

/// Scripting refused becomes local. `2`, the network, includes local: a
/// person chose it, and it stays.
fn set_scripting(lines: &mut Lines, line: Option<usize>) -> Result<(), FormatError> {
    let Some(line) = line else {
        return Ok(());
    };
    match lines.value(line) {
        b"1" | b"2" => {}
        b"0" => lines.set(line, b"1"),
        _ => return unknown(format!("value of {SCRIPTING}")),
    }
    Ok(())
}

/// `.config.data` with the Banc volume.
pub fn volumes(system: System, content: &[u8]) -> Result<Vec<u8>, FormatError> {
    let mut lines = Lines::parse(content)?;
    let count = lines.number(VOLUMES_COUNT)?;
    let mut entries: BTreeMap<(&str, usize), usize> = BTreeMap::new();
    for (index, key) in lines.keys() {
        let Some((kind, number)) = key
            .strip_prefix(VOLUMES)
            .and_then(|rest| rest.rsplit_once('_'))
        else {
            continue;
        };
        let known = VOLUME_KINDS.iter().find(|known| **known == kind);
        let (Some(kind), Some(number)) = (known, canonical(number)) else {
            return unknown(format!("key {key}"));
        };
        if number > count {
            return unknown(format!("{key} is above {VOLUMES_COUNT}"));
        }
        if entries.insert((kind, number), index).is_some() {
            return unknown(format!("{key} is there twice"));
        }
    }
    let of_kind = |wanted: &'static str| {
        entries
            .iter()
            .filter(move |((kind, _), _)| *kind == wanted)
            .map(|(&(_, number), &line)| (number, line))
    };
    check_numbers(VOLUMES_COUNT, count, of_kind("Mount").map(|(n, _)| n))?;

    let (root, mapped) = system.paths();
    let with = |kind, path| -> Vec<usize> {
        of_kind(kind)
            .filter(|&(_, line)| same_path(lines.value(line), path))
            .map(|(number, _)| number)
            .collect()
    };
    match one_place(&with("Mount", root), &with("MappedMount", mapped))? {
        Some(number) => {
            let key = format!("{VOLUMES}MappedMount_{number}");
            lines.set_paths(
                entries[&("Mount", number)],
                root,
                entries.get(&("MappedMount", number)),
                &key,
                mapped,
            )?;
        }
        None => {
            let number = count + 1;
            let mut block = vec![
                setting(&format!("{VOLUMES}Mount_{number}"), root.as_bytes()),
                setting(&format!("{VOLUMES}MappedMount_{number}"), mapped.as_bytes()),
            ];
            if system == System::Windows {
                block.push(setting(&format!("{VOLUMES}DirectIO_{number}"), b"1"));
            }
            let count_line = lines.find(VOLUMES_COUNT)?;
            let last = entries.values().max().copied().or(count_line);
            if let Some(line) = count_line {
                lines.set(line, number.to_string().as_bytes());
            }
            lines.insert_after(last, block)?;
        }
    }
    Ok(lines.into_bytes())
}

/// The entry of the Banc volume, from those that have its path and those
/// that have its other form.
fn one_place(roots: &[usize], mapped: &[usize]) -> Result<Option<usize>, FormatError> {
    if roots.len() > 1 {
        return unknown("the Banc volume is there twice");
    }
    let ours = roots.first().copied();
    if mapped.iter().any(|&number| Some(number) != ours) {
        return Err(FormatError::Conflict);
    }
    Ok(ours)
}

/// The entries must be numbered from 1 to the count, without a gap.
fn check_numbers(
    key: &str,
    count: usize,
    numbers: impl Iterator<Item = usize>,
) -> Result<(), FormatError> {
    let mut found = 0;
    for number in numbers {
        found += 1;
        if number != found {
            return unknown(format!("entry {found} is missing"));
        }
    }
    if found == count {
        Ok(())
    } else {
        unknown(format!("{key} says {count}, {found} found"))
    }
}

/// A number as Resolve writes it: no sign, no leading zero.
fn canonical(text: &str) -> Option<usize> {
    let number: usize = text.parse().ok()?;
    (number.to_string() == text).then_some(number)
}

/// Same location, whatever the case, the separators and the last one. Case
/// never tells two volumes apart on macOS and Windows.
fn same_path(value: &[u8], path: &str) -> bool {
    let clean = |text: &[u8]| -> Vec<u8> {
        let mut text: Vec<u8> = text
            .iter()
            .map(|&byte| match byte {
                b'\\' => b'/',
                other => other.to_ascii_lowercase(),
            })
            .collect();
        while text.last() == Some(&b'/') {
            text.pop();
        }
        text
    };
    clean(value) == clean(path.as_bytes())
}

fn setting(key: &str, value: &[u8]) -> Vec<u8> {
    [key.as_bytes(), b" = ", value].concat()
}

/// Lines cut at each line feed: settings, and others that Resolve writes too,
/// such as a path alone. Joined again, they give the same bytes.
struct Lines(Vec<Vec<u8>>);

/// Whether a line that is not a setting looks like one that Banc writes or
/// reads, in a form that it does not know. Such a line is not left aside:
/// Resolve could read it as the setting.
fn is_suspect(line: &[u8]) -> bool {
    let line = line.trim_ascii_start().to_ascii_lowercase();
    // The end of `System.Scripting.Mode`, `Site.1.FS.` and `IoFsNum`.
    let ours: [&[u8]; 3] = [b"scripting.mode", b".fs.", b"iofs"];
    let equal = line.iter().position(|&b| b == b'=' || b == b':');
    let key = &line[..equal.unwrap_or(line.len())];
    let is_path = matches!(line.first(), Some(b'/' | b'\\')) || line.get(1..2) == Some(b":");
    !is_path
        && ours
            .iter()
            .any(|name| key.windows(name.len()).any(|part| part == *name))
}

impl Lines {
    fn parse(content: &[u8]) -> Result<Self, FormatError> {
        let marked = content.starts_with(b"\xef\xbb\xbf");
        if marked || content.contains(&b'\r') || content.contains(&0) {
            return unknown("not a text file with simple line feeds");
        }
        let lines: Vec<Vec<u8>> = content.split(|&b| b == b'\n').map(<[u8]>::to_vec).collect();
        for (index, line) in lines.iter().enumerate() {
            if split(line).is_none() && is_suspect(line) {
                return unknown(format!("line {}", index + 1));
            }
        }
        Ok(Self(lines))
    }

    fn keys(&self) -> impl Iterator<Item = (usize, &str)> {
        self.0
            .iter()
            .enumerate()
            .filter_map(|(index, line)| Some((index, split(line)?.0)))
    }

    /// The line of `key`, which may be there only once.
    fn find(&self, key: &str) -> Result<Option<usize>, FormatError> {
        let mut found = self.keys().filter(|(_, other)| *other == key);
        let first = found.next().map(|(index, _)| index);
        if found.next().is_some() {
            return unknown(format!("{key} is there twice"));
        }
        Ok(first)
    }

    fn number(&self, key: &str) -> Result<usize, FormatError> {
        let Some(line) = self.find(key)? else {
            return unknown(format!("no {key}"));
        };
        std::str::from_utf8(self.value(line))
            .ok()
            .and_then(canonical)
            .ok_or_else(|| FormatError::Unknown(format!("value of {key}")))
    }

    fn value(&self, line: usize) -> &[u8] {
        split(&self.0[line]).map_or(&[], |(_, value)| value)
    }

    fn set(&mut self, line: usize, value: &[u8]) {
        if let Some((key, old)) = split(&self.0[line]) {
            if old != value {
                self.0[line] = setting(key, value);
            }
        }
    }

    /// Repairs the two paths of an entry. The second may be missing.
    fn set_paths(
        &mut self,
        root_line: usize,
        root: &str,
        mapped_line: Option<&usize>,
        mapped_key: &str,
        mapped: &str,
    ) -> Result<(), FormatError> {
        self.set(root_line, root.as_bytes());
        match mapped_line {
            Some(&line) => {
                self.set(line, mapped.as_bytes());
                Ok(())
            }
            None => self.insert_after(
                Some(root_line),
                vec![setting(mapped_key, mapped.as_bytes())],
            ),
        }
    }

    /// Adds settings after `line`, or after the last setting: what follows
    /// that one, up to the end of the file, may be a list of its own. A line
    /// that is not a setting may belong to the one just before it: nothing
    /// goes in between.
    fn insert_after(&mut self, line: Option<usize>, new: Vec<Vec<u8>>) -> Result<(), FormatError> {
        let last = self.keys().map(|(index, _)| index).last();
        let at = line.or(last).map_or(0, |line| line + 1);
        if let Some(next) = self.0.get(at) {
            if !next.is_empty() && split(next).is_none() {
                return unknown(format!("line {} follows a setting", at + 1));
            }
        }
        self.0.splice(at..at, new);
        Ok(())
    }

    fn into_bytes(self) -> Vec<u8> {
        self.0.join(&b'\n')
    }
}

/// `key = value`. The value may be empty.
fn split(line: &[u8]) -> Option<(&str, &[u8])> {
    let at = line.windows(2).position(|pair| pair == b" =")?;
    let key = std::str::from_utf8(&line[..at]).ok()?;
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let value = match &line[at + 2..] {
        [] => &[],
        [b' ', value @ ..] => value,
        _ => return None,
    };
    Some((key, value))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    // The shape of the files of P1, with other settings around.
    pub const MAC_CONFIG: &str = "\
Site.1.Name = Local
Site.1.FS.Count = 2
Site.1.FS.1.Type = IOFileSys
Site.1.FS.1.Root = /Users/léa/Movies
Site.1.FS.1.MappedRoot = 
Site.1.FS.1.MacDIO = 1
Site.1.FS.1.BrightClip = 0
Site.1.FS.2.Type = IOFileSys
Site.1.FS.2.Root = /Volumes
Site.1.FS.2.MappedRoot = 
Site.1.FS.2.MacDIO = 1
Site.1.FS.2.BrightClip = 0
System.Memory.Limit = 24
System.Scripting.Mode = 0
UI.Language = fr
";
    pub const MAC_VOLUMES: &str = "\
IoFsNum = 1
IoFsMount_1 = /Users/léa/Movies
IoFsMappedMount_1 = 
Other = 3
";
    pub const PC_CONFIG: &str = "\
Site.1.FS.Count = 2
Site.1.FS.1.Type = IOFileSys
Site.1.FS.1.Root = E:\\Cache
Site.1.FS.1.MappedRoot = 
Site.1.FS.1.DIO = 1
Site.1.FS.1.BrightClip = 0
Site.1.FS.2.Type = ResolveVirtual
Site.1.FS.2.Root = ResolveVirtual
System.Scripting.Mode = 1
";
    pub const PC_VOLUMES: &str = "\
IoFsNum = 1
IoFsMount_1 = E:\\Cache
IoFsMappedMount_1 = 
IoFsDirectIO_1 = 1
";

    const MAC_BLOCK: &str = "\
Site.1.FS.3.Type = IOFileSys
Site.1.FS.3.Root = /Volumes/Banc
Site.1.FS.3.MappedRoot = B:\\
Site.1.FS.3.MacDIO = 1
Site.1.FS.3.BrightClip = 0
";
    const PC_BLOCK: &str = "\
Site.1.FS.3.Type = IOFileSys
Site.1.FS.3.Root = B:\\
Site.1.FS.3.MappedRoot = /Volumes/Banc
Site.1.FS.3.DIO = 1
Site.1.FS.3.BrightClip = 0
";

    fn edit_config(system: System, text: &str) -> String {
        String::from_utf8(config(system, text.as_bytes()).unwrap()).unwrap()
    }

    fn edit_volumes(system: System, text: &str) -> String {
        String::from_utf8(volumes(system, text.as_bytes()).unwrap()).unwrap()
    }

    fn refused_config(text: &str) {
        let result = config(System::MacOs, text.as_bytes());
        assert!(
            matches!(result, Err(FormatError::Unknown(_))),
            "{result:?} for {text}"
        );
    }

    fn refused_volumes(text: &str) {
        let result = volumes(System::MacOs, text.as_bytes());
        assert!(
            matches!(result, Err(FormatError::Unknown(_))),
            "{result:?} for {text}"
        );
    }

    #[test]
    fn unknown_formats_are_refused() {
        for text in [
            "",
            "<xml/>",
            "Site.1.FS.Count: 2",
            "Site.1.FS.Count=2",
            "[Site]\nSite.1.FS.Count = 0\n",
            "\0\0",
        ] {
            refused_config(text);
            refused_volumes(text);
        }
        refused_config(&MAC_CONFIG.replace('\n', "\r\n"));
        refused_volumes(&MAC_VOLUMES.replace('\n', "\r\n"));
        let mut marked = b"\xef\xbb\xbf".to_vec();
        marked.extend(MAC_CONFIG.as_bytes());
        assert!(config(System::MacOs, &marked).is_err());
        // Settings of Banc in a form that is not known.
        for line in [
            "Site.1.FS.3.Root=/x",
            "Site.1.FS.3.Root: /x",
            " Site.1.FS.3.Root = /x",
            "site.1.fs.count =3",
            "System.Scripting.Mode=1",
            "System.Scripting.Mode",
            "[Site.1.FS.3]",
        ] {
            refused_config(&format!("{MAC_CONFIG}{line}\n"));
        }
        refused_volumes(&format!("{MAC_VOLUMES}IoFsMount_2=/x\n"));
    }

    /// The shape of the file of a PC with Resolve 21.1: 174 lines with the
    /// empty one that ends it, 40 empty ones, and a path alone near the end.
    fn pc_file() -> String {
        let mut lines: Vec<String> = PC_CONFIG.lines().map(str::to_owned).collect();
        lines.retain(|line| !line.contains("Scripting"));
        lines.push("System.Scripting.Mode = 0".to_owned());
        let numbers = 90 - lines.iter().filter(|line| ends_with_number(line)).count();
        lines.extend((0..numbers).map(|n| format!("Site.1.Number.{n} = {n}")));
        lines.extend((0..4).map(|n| format!("UI.Empty.{n} = ")));
        lines.extend((0..4).map(|n| format!("UI.Folder.{n} = C:\\Users\\someone\\Vidéos {n}")));
        let texts = 133 - lines.len() - 1;
        lines.extend((0..texts).map(|n| format!("UI.Text.{n} = some text, {n}")));
        // Empty lines between the groups.
        for n in 0..38 {
            lines.insert(12 + n * 4, String::new());
        }
        lines.push("CrashReport.AutoSend = 1".to_owned());
        lines.extend(["", "//server/share", "", ""].map(str::to_owned));
        lines.join("\n")
    }

    fn ends_with_number(line: &str) -> bool {
        line.rsplit_once(" = ")
            .is_some_and(|(_, value)| value.parse::<u32>().is_ok())
    }

    #[test]
    fn the_file_of_a_real_pc() {
        let text = pc_file();
        let lines: Vec<&str> = text.split('\n').collect();
        // As counted there, the end of the last line apart.
        assert_eq!(lines.len() - 1, 174);
        assert_eq!(lines[172], "//server/share");
        assert_eq!(lines[..174].iter().filter(|l| l.is_empty()).count(), 40);
        assert_eq!(lines.iter().filter(|l| ends_with_number(l)).count(), 91);
        assert_eq!(lines.iter().filter(|l| l.ends_with(" = ")).count(), 5);

        let edited = edit_config(System::Windows, &text);
        let expected = text
            .replace("Count = 2", "Count = 3")
            .replace("Mode = 0", "Mode = 1")
            .replace(
                "Site.1.FS.2.Root = ResolveVirtual\n",
                &format!("Site.1.FS.2.Root = ResolveVirtual\n{PC_BLOCK}"),
            );
        assert_eq!(edited, expected);
        assert_eq!(edit_config(System::Windows, &edited), edited);
    }

    #[test]
    fn lines_that_are_not_settings_stay_where_they_are() {
        for others in [
            "",
            "//server/share\n",
            "//server/share\n//server/my share = 2\n",
            "\\\\server\\share\nD:\\Rushes\n/Volumes/Other.fs.1\n",
            "\n\n/Volumes/A\n\nfree text\n",
            "/Volumes/no line feed",
        ] {
            let end = format!("\n{others}");
            let edited = edit_config(System::MacOs, &format!("{MAC_CONFIG}{end}"));
            assert_eq!(edited, edit_config(System::MacOs, MAC_CONFIG) + &end);
            let edited = edit_volumes(System::MacOs, &format!("{MAC_VOLUMES}{end}"));
            assert_eq!(edited, edit_volumes(System::MacOs, MAC_VOLUMES) + &end);
        }
        // Nothing to put the scripting next to: before the list, not in it.
        let bare = MAC_CONFIG
            .replace("System.Scripting.Mode = 0\n", "")
            .replace("System.Memory", "Memory");
        let edited = edit_config(System::MacOs, &format!("{bare}\n//server/share\n"));
        assert!(
            edited.ends_with("UI.Language = fr\nSystem.Scripting.Mode = 1\n\n//server/share\n"),
            "{edited}"
        );
    }

    #[test]
    fn nothing_goes_between_a_setting_and_a_line_that_may_be_its_own() {
        refused_config(&MAC_CONFIG.replace("System.Memory", "//server/share\nSystem.Memory"));
        refused_volumes(&MAC_VOLUMES.replace("Other = 3", "//server/share"));
        // Already right: nothing to add there, so nothing to doubt.
        let right = edit_config(System::MacOs, MAC_CONFIG);
        let right = right.replace("System.Memory", "//server/share\nSystem.Memory");
        assert_eq!(edit_config(System::MacOs, &right), right);
    }

    #[test]
    fn unexpected_counts_are_refused() {
        for count in ["0", "1", "3", "-2", "02", "two", "", "2 "] {
            let line = format!("Site.1.FS.Count = {count}");
            refused_config(&MAC_CONFIG.replace("Site.1.FS.Count = 2", &line));
        }
        for count in ["0", "2", "x", ""] {
            refused_volumes(&MAC_VOLUMES.replace("IoFsNum = 1", &format!("IoFsNum = {count}")));
        }
        refused_config(&MAC_CONFIG.replace("Site.1.FS.Count = 2\n", ""));
        refused_volumes(&MAC_VOLUMES.replace("IoFsNum = 1\n", ""));
        // The right number of entries, with a gap.
        refused_config(&MAC_CONFIG.replace("FS.2.", "FS.3."));
        refused_volumes(&MAC_VOLUMES.replace("_1", "_2"));
    }

    #[test]
    fn repeated_keys_are_refused() {
        for line in [
            "Site.1.FS.Count = 2",
            "Site.1.FS.1.Root = /x",
            "System.Scripting.Mode = 1",
        ] {
            refused_config(&format!("{MAC_CONFIG}{line}\n"));
        }
        refused_volumes(&format!("{MAC_VOLUMES}IoFsNum = 1\n"));
        refused_volumes(&format!("{MAC_VOLUMES}IoFsMount_1 = /x\n"));
        let twice = edit_config(System::MacOs, MAC_CONFIG)
            .replace("Root = /Volumes\n", "Root = /Volumes/Banc/\n");
        refused_config(&twice);
    }

    #[test]
    fn unknown_fields_are_refused() {
        refused_config(&MAC_CONFIG.replace("FS.1.BrightClip", "FS.1.Shiny"));
        refused_config(&MAC_CONFIG.replace("Site.1.FS.1.MacDIO = 1\n", ""));
        refused_config(&format!("{MAC_CONFIG}Site.1.FS.Mode = 1\n"));
        refused_config(&format!("{MAC_CONFIG}Site.1.FS.1.New = 1\n"));
        refused_volumes(&format!("{MAC_VOLUMES}IoFsColor_1 = 1\n"));
        refused_volumes(&format!("{MAC_VOLUMES}IoFsMappedMount_2 = x\n"));
        // The files of the other system.
        refused_config(&MAC_CONFIG.replace("MacDIO", "DIO"));
        // Nothing to take as a model.
        refused_config(&MAC_CONFIG.replace("IOFileSys", "Cloud"));
        refused_config("Site.1.FS.Count = 0\n");
        refused_config(&MAC_CONFIG.replace("Mode = 0", "Mode = 7"));
        refused_config(&MAC_CONFIG.replace("Mode = 0", "Mode = "));
    }

    #[test]
    fn a_mapping_made_by_someone_is_a_conflict() {
        let taken = MAC_CONFIG.replacen("MappedRoot = ", "MappedRoot = b:", 1);
        assert_eq!(
            config(System::MacOs, taken.as_bytes()),
            Err(FormatError::Conflict)
        );
        let taken = MAC_VOLUMES.replace("MappedMount_1 = ", "MappedMount_1 = B:\\");
        assert_eq!(
            volumes(System::MacOs, taken.as_bytes()),
            Err(FormatError::Conflict)
        );
    }

    #[test]
    fn added_on_macos() {
        let expected = MAC_CONFIG
            .replace("Count = 2", "Count = 3")
            .replace("Mode = 0", "Mode = 1")
            .replace("System.Memory", &format!("{MAC_BLOCK}System.Memory"));
        let edited = edit_config(System::MacOs, MAC_CONFIG);
        assert_eq!(edited, expected);
        assert_eq!(edit_config(System::MacOs, &edited), edited);

        let edited = edit_volumes(System::MacOs, MAC_VOLUMES);
        assert_eq!(
            edited,
            "IoFsNum = 2\nIoFsMount_1 = /Users/léa/Movies\nIoFsMappedMount_1 = \n\
             IoFsMount_2 = /Volumes/Banc\nIoFsMappedMount_2 = B:\\\nOther = 3\n"
        );
        assert_eq!(edit_volumes(System::MacOs, &edited), edited);
    }

    #[test]
    fn added_on_windows() {
        let expected = PC_CONFIG
            .replace("Count = 2", "Count = 3")
            .replace("System.", &format!("{PC_BLOCK}System."));
        let edited = edit_config(System::Windows, PC_CONFIG);
        assert_eq!(edited, expected);
        assert_eq!(edit_config(System::Windows, &edited), edited);

        let edited = edit_volumes(System::Windows, PC_VOLUMES);
        let expected = PC_VOLUMES.replace("Num = 1", "Num = 2")
            + "IoFsMount_2 = B:\\\nIoFsMappedMount_2 = /Volumes/Banc\nIoFsDirectIO_2 = 1\n";
        assert_eq!(edited, expected);
        assert_eq!(edit_volumes(System::Windows, &edited), edited);
    }

    #[test]
    fn any_number_of_entries() {
        let mut text = String::from("Site.1.FS.Count = 12\n");
        for n in 1..=12 {
            let block = MAC_BLOCK
                .replace("FS.3.", &format!("FS.{n}."))
                .replace("/Volumes/Banc", &format!("/Volumes/Disk{n}"))
                .replace("B:\\", "");
            text += &block;
        }
        let edited = edit_config(System::MacOs, &text);
        let expected = text.replace("Count = 12", "Count = 13")
            + &MAC_BLOCK.replace("FS.3.", "FS.13.")
            + "System.Scripting.Mode = 1\n";
        assert_eq!(edited, expected);

        assert_eq!(
            edit_volumes(System::MacOs, "IoFsNum = 0\nOther = 1\n"),
            "IoFsNum = 1\nIoFsMount_1 = /Volumes/Banc\nIoFsMappedMount_1 = B:\\\nOther = 1\n"
        );
    }

    #[test]
    fn a_wrong_entry_is_repaired_and_nothing_else() {
        let right = edit_config(System::MacOs, MAC_CONFIG);
        for wrong in [
            right.replace("MappedRoot = B:\\", "MappedRoot = "),
            right.replace("MappedRoot = B:\\", "MappedRoot = Z:\\"),
            right.replace("Site.1.FS.3.MappedRoot = B:\\\n", ""),
            right.replace("Root = /Volumes/Banc\n", "Root = /Volumes/banc/\n"),
            right.replace("Mode = 1", "Mode = 0"),
        ] {
            assert_ne!(wrong, right);
            assert_eq!(edit_config(System::MacOs, &wrong), right);
        }
        refused_config(&right.replace("FS.3.Type = IOFileSys", "FS.3.Type = Cloud"));

        let right = edit_volumes(System::Windows, PC_VOLUMES);
        for wrong in [
            right.replace("= /Volumes/Banc", "= /mnt/other"),
            right.replace("IoFsMappedMount_2 = /Volumes/Banc\n", ""),
            right.replace("Mount_2 = B:\\", "Mount_2 = b:"),
        ] {
            assert_ne!(wrong, right);
            assert_eq!(edit_volumes(System::Windows, &wrong), right);
        }
    }

    #[test]
    fn scripting_open_to_the_network_stays() {
        let network = MAC_CONFIG.replace("Mode = 0", "Mode = 2");
        assert!(edit_config(System::MacOs, &network).contains("Mode = 2\n"));
    }

    #[test]
    fn missing_scripting_is_added_and_the_end_of_the_file_kept() {
        let without = MAC_CONFIG.replace("System.Scripting.Mode = 0\n", "");
        let edited = edit_config(System::MacOs, &without);
        assert!(edited.contains("System.Memory.Limit = 24\nSystem.Scripting.Mode = 1\nUI"));
        let cut = PC_VOLUMES.trim_end();
        assert!(edit_volumes(System::Windows, cut).ends_with("IoFsDirectIO_2 = 1"));
    }

    #[test]
    fn bytes_that_are_not_utf8_are_kept() {
        let mut text = MAC_CONFIG.as_bytes().to_vec();
        text.extend(b"User.Folder = /Users/l\xe9a\n");
        let edited = config(System::MacOs, &text).unwrap();
        assert!(edited.ends_with(b"User.Folder = /Users/l\xe9a\n"));
    }
}

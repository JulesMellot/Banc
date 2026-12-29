//! The listing of a card, to add its camera: names, sizes and dates, never a
//! content. A sample of the tests has the same form.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use super::super::ingest::plan::Card;
use super::super::sort::{sort, Days, Dropped, Kind};
use super::super::Stamp;
use super::{date_of, family_of, places};

/// Before a proxy whose original is not known.
pub(super) const UNSURE: &str = "# original unknown: ";

pub fn of(folder: &Path) -> io::Result<String> {
    // Like the copy: what a system leaves on every disk is not there.
    let card = Card::read(folder, "")?;
    let mut text = write(card.files);
    for path in card.left_out {
        text.push_str(&format!("# left out: {}\n", plain(&path)));
    }
    Ok(text)
}

/// No line and no column comes from a name.
fn plain(path: &str) -> String {
    path.replace(|c: char| c.is_control(), "?")
}

fn day(date: i64) -> String {
    let (year, month, day) = banc_backup::dates::civil(date);
    format!("{year}-{month:02}-{day:02}")
}

pub(super) fn write(files: BTreeMap<String, Stamp>) -> String {
    let paths = || files.keys().map(String::as_str);
    let family = family_of(paths()).map_or("unknown", |camera| &camera.id);
    let places = places(paths());
    let dates = files
        .iter()
        .filter_map(|(path, stamp)| date_of(path, *stamp));
    let mut text = format!("family: {family}\n");
    let date = dates.min().map(day);
    let drop = Dropped {
        is_disk: true,
        files: files.clone(),
        ..Dropped::default()
    };
    let groups = sort(&[drop], &Days::default());
    if let [group] = groups.as_slice() {
        if group.kind == Kind::Card && group.camera_known {
            text.push_str(&format!("camera: {}\n", group.camera));
        }
    }
    if let Some(date) = date {
        text.push_str(&format!("date: {date}\n"));
    }
    text.push('\n');
    for (path, stamp) in &files {
        text.push_str(&plain(path));
        if let Some(target) = places.moved.get(path) {
            text.push_str(&format!(" -> {}", plain(target)));
        }
        let date = super::super::sort::date_of(*stamp).map_or("-".to_owned(), day);
        text.push_str(&format!("\t{}\t{date}\n", stamp.size));
    }
    for path in &places.unsure {
        text.push_str(&format!("{UNSURE}{}\n", plain(path)));
    }
    text
}

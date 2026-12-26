//! What someone draws on a picture of an export.
//!
//! It comes from a browser that nobody knows, and is shown to the team, then
//! made into a picture on a workstation: numbers in known limits, tools and
//! colors of a short list, and nothing else. Never SVG, HTML or a file.

use serde::{Deserialize, Serialize};

use crate::control::MAX_FRAME;

/// The width of the picture, and its height, whatever the size on the screen:
/// a point is relative to the picture, not to the player.
pub const SIDE: u16 = 10_000;
/// How thick a stroke is, on the same scale, relative to the width.
pub const THICKNESS: u16 = 40;
pub const MOST_STROKES: usize = 40;
/// In all the strokes of one drawing.
pub const MOST_POINTS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    /// Freehand, through each point.
    Pen,
    /// From the first point to the second, which has the head.
    Arrow,
    /// Two opposite corners.
    Rect,
}

/// Each has a dark edge around it, to be seen on any picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ink {
    Red,
    Yellow,
    Green,
    White,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    pub tool: Tool,
    pub color: Ink,
    /// Across, then down.
    pub points: Vec<[u16; 2]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drawing {
    /// The first is under the others.
    pub strokes: Vec<Stroke>,
}

impl Drawing {
    /// Reading the JSON only checks the kinds: this checks the limits.
    pub fn is_valid(&self) -> bool {
        let points: usize = self.strokes.iter().map(|stroke| stroke.points.len()).sum();
        (1..=MOST_STROKES).contains(&self.strokes.len())
            && points <= MOST_POINTS
            && self.strokes.iter().all(Stroke::is_valid)
    }
}

impl Stroke {
    fn is_valid(&self) -> bool {
        let count = self.points.len();
        let enough = match self.tool {
            Tool::Pen => count >= 1,
            Tool::Arrow | Tool::Rect => count == 2,
        };
        enough && self.points.iter().flatten().all(|place| *place <= SIDE)
    }
}

/// The picture of a comment, for a timeline of this size. The same strokes
/// always give the same file, whoever makes it.
pub fn picture_name(comment: i64, width: u32, height: u32) -> String {
    format!("comment-{comment}-{width}x{height}.png")
}

/// Whether Banc made this file of a project from a drawing, in the folder of
/// [`crate::folders::Layout::review_pictures`]. Only Banc writes there: such a
/// file is never imported, consolidated nor taken for a source.
pub fn is_picture(path: &str) -> bool {
    let Some((folder, name)) = path.rsplit_once('/') else {
        return false;
    };
    let numbers = name
        .strip_prefix("comment-")
        .and_then(|name| name.strip_suffix(".png"))
        .and_then(|name| name.split_once('-'))
        .and_then(|(comment, size)| Some((comment, size.split_once('x')?)));
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    crate::folders::is_review_pictures(folder)
        && numbers.is_some_and(|(comment, (width, height))| {
            [comment, width, height].into_iter().all(is_number)
        })
}

/// An export that was commented on, for a workstation of the team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviewed {
    /// Also the cursor of the next page.
    pub id: i64,
    pub link: i64,
    /// Of the link, typed by an admin.
    pub title: String,
    pub number: i64,
    pub path: String,
    /// The name of the timeline when it was rendered.
    pub timeline: Option<String>,
    /// When the export was published.
    pub at: i64,
    pub width: u32,
    pub height: u32,
    /// Frames per second, as a fraction.
    pub rate: (u32, u32),
    pub frames: u32,
    /// The time code of the first frame, counted in frames. `None`: the file
    /// does not say.
    pub start_frame: Option<u32>,
    pub drop_frame: bool,
    /// Without the answers.
    pub comments: u32,
    pub drawings: u32,
    /// The last version of the project when the export was published.
    pub project_version: Option<u32>,
    /// Another version of the project came after it.
    pub changed_since: bool,
}

/// What someone said of a picture. The text and the name were typed by people
/// that nobody knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    /// Also the cursor of the next page.
    pub id: i64,
    /// The comment that this one answers.
    pub parent: Option<i64>,
    pub team: bool,
    pub name: String,
    pub text: String,
    pub frame: u32,
    pub drawing: Option<Drawing>,
    pub at: i64,
    pub done: bool,
}

/// Room in a frame for what goes around a page.
const AROUND: usize = 1024;

/// The first of these entries that fit in one frame. `true`: others are left.
/// One alone always fits, with the limits of a comment and of a drawing.
pub fn page<T: Serialize>(mut all: Vec<T>) -> (Vec<T>, bool) {
    let mut room = MAX_FRAME - AROUND;
    let fit = all.iter().take_while(|one| {
        let size = serde_json::to_vec(one).map_or(usize::MAX, |json| json.len() + 1);
        let fits = size <= room;
        room = room.saturating_sub(size);
        fits
    });
    let fit = fit.count();
    let more = fit < all.len();
    all.truncate(fit);
    (all, more)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Layout;

    fn read(json: &str) -> Option<Drawing> {
        let drawing: Drawing = serde_json::from_str(json).ok()?;
        drawing.is_valid().then_some(drawing)
    }

    fn one(tool: &str, color: &str, points: &str) -> String {
        format!(r#"{{"strokes":[{{"tool":"{tool}","color":"{color}","points":{points}}}]}}"#)
    }

    #[test]
    fn known_strokes_come_back_as_they_were() {
        for (tool, points) in [
            ("pen", "[[0,0]]"),
            ("pen", "[[0,0],[5,5],[10000,10000]]"),
            ("arrow", "[[1,2],[3,4]]"),
            ("rect", "[[3,4],[1,2]]"),
        ] {
            for color in ["red", "yellow", "green", "white"] {
                let json = one(tool, color, points);
                let drawing = read(&json).unwrap();
                assert_eq!(serde_json::to_string(&drawing).unwrap(), json);
            }
        }
    }

    #[test]
    fn anything_else_is_refused() {
        let ok = "[[1,1],[2,2]]";
        for json in [
            r#"{"strokes":[]}"#.to_owned(),
            "{}".to_owned(),
            r#""<svg onload=alert(1)>""#.to_owned(),
            one("text", "red", ok),
            one("pen", "#ff0000", ok),
            one("pen", "url(https://a.example)", ok),
            one("pen", "red", "[]"),
            one("pen", "red", "[[1]]"),
            one("pen", "red", "[[1,2,3]]"),
            one("pen", "red", "[[-1,2]]"),
            one("pen", "red", "[[1.5,2]]"),
            one("pen", "red", "[[1,10001]]"),
            one("pen", "red", "[[1,70000]]"),
            one("pen", "red", "[[\"1\",2]]"),
            one("pen", "red", "[[null,2]]"),
            one("arrow", "red", "[[1,1]]"),
            one("arrow", "red", "[[1,1],[2,2],[3,3]]"),
            one("rect", "red", "[[1,1]]"),
            one("pen", "red", ok).replace("\"tool\"", "\"text\":\"a\",\"tool\""),
            one("pen", "red", ok).replace("\"strokes\"", "\"html\":\"a\",\"strokes\""),
        ] {
            assert!(read(&json).is_none(), "{json}");
        }
    }

    #[test]
    fn a_picture_is_known_by_its_whole_path() {
        for layout in [Layout::Classic, Layout::Numbered] {
            let folder = layout.review_pictures();
            let path = format!("{folder}/{}", picture_name(12, 1920, 1080));
            assert!(crate::project::valid_path(&path));
            assert!(is_picture(&path) && is_picture(&path.to_lowercase()));
        }
        for other in [
            "comment-12-1920x1080.png",
            "Graphics/comment-12-1920x1080.png",
            "Graphics/Banc review/logo.png",
            "Graphics/Banc review/comment--1x1.png",
            "Graphics/Banc review/comment-1-1920.png",
            "Graphics/Banc review/sub/comment-1-1920x1080.png",
            "Rushes/Banc review/comment-1-1920x1080.png",
        ] {
            assert!(!is_picture(other), "{other}");
        }
    }

    #[test]
    fn the_largest_comment_fits_in_a_page() {
        let comment = |id| Comment {
            id,
            parent: Some(i64::MAX),
            team: false,
            name: "\u{1f600}".repeat(60),
            text: "\u{1f600}".repeat(2_000),
            frame: u32::MAX,
            drawing: Some(Drawing {
                strokes: vec![Stroke {
                    tool: Tool::Pen,
                    color: Ink::Yellow,
                    points: vec![[SIDE, SIDE]; MOST_POINTS],
                }],
            }),
            at: i64::MAX,
            done: false,
        };
        let (kept, more) = page((0..5).map(comment).collect());
        assert!(more && !kept.is_empty() && kept[0].id == 0);
        assert!(serde_json::to_vec(&kept).unwrap().len() < MAX_FRAME);
        assert_eq!(page(Vec::<Comment>::new()), (Vec::new(), false));
    }

    #[test]
    fn a_drawing_has_a_size() {
        let stroke = |points| Stroke {
            tool: Tool::Pen,
            color: Ink::Red,
            points: vec![[1, 1]; points],
        };
        let valid = |strokes| Drawing { strokes }.is_valid();
        assert!(valid(vec![stroke(1); MOST_STROKES]));
        assert!(!valid(vec![stroke(1); MOST_STROKES + 1]));
        assert!(valid(vec![stroke(MOST_POINTS / 2); 2]));
        assert!(!valid(vec![stroke(MOST_POINTS / 2 + 1); 2]));
    }
}

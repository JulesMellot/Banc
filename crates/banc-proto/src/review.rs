//! What someone draws on a picture of an export.
//!
//! It comes from a browser that nobody knows, and is shown to the team, then
//! made into a picture on a workstation: numbers in known limits, tools and
//! colors of a short list, and nothing else. Never SVG, HTML or a file.

use serde::{Deserialize, Serialize};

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

#[cfg(test)]
mod tests {
    use super::*;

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

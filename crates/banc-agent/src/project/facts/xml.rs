//! The files beside the clips, and the same XML inside some of them. Small
//! known documents: only elements, attributes and texts are read. Nothing is
//! expanded nor fetched.

use banc_proto::clip::{ClipFacts, Rate};

pub(super) const MAX_XML: usize = 512 * 1024;
const MAX_DEPTH: usize = 32;

/// An element, without the prefix of its namespace.
struct Element<'a> {
    name: &'a str,
    attributes: &'a str,
    /// The text right after its tag.
    text: &'a str,
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn plain(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

impl Element<'_> {
    fn get(&self, wanted: &str) -> Option<String> {
        let mut rest = self.attributes;
        loop {
            let (name, after) = rest.split_once('=')?;
            let after = after.trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, next) = after[1..].split_once(quote)?;
            if local(name.trim()) == wanted {
                return Some(plain(value.trim())).filter(|value| !value.is_empty());
            }
            rest = next;
        }
    }

    fn text(&self) -> Option<String> {
        Some(plain(self.text.trim())).filter(|text| !text.is_empty())
    }
}

/// Goes through the elements, each with the names of those around it.
fn walk<'a>(xml: &'a str, mut visit: impl FnMut(&[&'a str], &Element<'a>)) {
    let mut around: Vec<&str> = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        let skipped = [("!--", "-->"), ("![CDATA[", "]]>"), ("?", "?>"), ("!", ">")]
            .iter()
            .find(|(start, _)| rest.starts_with(start));
        if let Some((_, end)) = skipped {
            let Some(at) = rest.find(end) else { return };
            rest = &rest[at + end.len()..];
            continue;
        }
        let Some(end) = rest.find('>') else { return };
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        if tag.starts_with('/') {
            around.pop();
            continue;
        }
        let (tag, alone) = match tag.strip_suffix('/') {
            Some(tag) => (tag, true),
            None => (tag, false),
        };
        let (name, attributes) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        let element = Element {
            name: local(name),
            attributes,
            text: match alone {
                true => "",
                false => &rest[..rest.find('<').unwrap_or(rest.len())],
            },
        };
        visit(&around, &element);
        if !alone {
            if around.len() == MAX_DEPTH {
                return;
            }
            around.push(element.name);
        }
    }
}

/// `23.98p`, `59.94i`: an `i` counts two fields per image.
fn rate(text: &str) -> Option<Rate> {
    let number = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let rate = Rate::of(number.parse().ok()?)?;
    match text.ends_with('i') {
        true => Rate::new(u64::from(rate.num), u64::from(rate.den) * 2),
        false => Some(rate),
    }
}

/// `2026-08-15T10:12:00+02:00`: the clock of the camera, without its zone.
pub(super) fn date(text: &str) -> Option<String> {
    let text = text.get(..19).unwrap_or(text);
    banc_proto::clip::valid_date(text).then(|| text.to_owned())
}

/// The document of Sony, `NonRealTimeMeta`, or a clip of P2.
pub(super) fn read(xml: &[u8]) -> ClipFacts {
    let xml = String::from_utf8_lossy(&xml[..xml.len().min(MAX_XML)]);
    let mut facts = ClipFacts::default();
    let mut root = None;
    walk(&xml, |around, element| {
        let root = *root.get_or_insert(element.name);
        match root {
            "NonRealTimeMeta" => sony(element, &mut facts),
            "P2Main" => p2(around, element, &mut facts),
            _ => {}
        }
    });
    facts
}

fn sony(element: &Element, facts: &mut ClipFacts) {
    let number = |name: &str| element.get(name)?.parse().ok();
    match element.name {
        "Duration" => facts.frames = element.get("value").and_then(|n| n.parse().ok()),
        "LtcChange" if facts.timecode.is_none() => {
            let starts = element.get("frameCount").as_deref() == Some("0");
            facts.timecode = element
                .get("value")
                .filter(|_| starts)
                .and_then(|value| ltc(&value));
        }
        "CreationDate" => facts.recorded = element.get("value").and_then(|v| date(&v)),
        "VideoFrame" => {
            facts.rate = element.get("formatFps").and_then(|v| rate(&v));
            facts.sensor_rate = element.get("captureFps").and_then(|v| rate(&v));
            let codec = element.get("videoCodec").unwrap_or_default();
            facts.codec = [("AVC", "H.264"), ("HEVC", "H.265"), ("X-OCN", "X-OCN")]
                .iter()
                .find(|(start, _)| codec.starts_with(start))
                .map(|(_, name)| (*name).to_owned());
        }
        "VideoLayout" => {
            facts.width = number("pixel");
            facts.height = number("numOfVerticalLine");
        }
        "Device" => {
            facts.make = element.get("manufacturer");
            facts.model = element.get("modelName");
        }
        "Lens" => facts.lens = element.get("modelName"),
        "Item" => match element.get("name").as_deref() {
            Some("CaptureGammaEquation") => facts.gamma = element.get("value").map(curve),
            Some("CaptureColorPrimaries") => facts.gamut = element.get("value").map(curve),
            _ => {}
        },
        _ => {}
    }
}

/// The names that everyone knows. The others stay as they are written.
fn curve(name: String) -> String {
    let known = match name.as_str() {
        "s-log2" => "S-Log2",
        "s-log3" | "s-log3-cine" => "S-Log3",
        "s-gamut" => "S-Gamut",
        "s-gamut3" => "S-Gamut3",
        "s-gamut3-cine" => "S-Gamut3.Cine",
        _ => return name,
    };
    known.to_owned()
}

/// Two digits each: images, seconds, minutes, hours. The sixth bit of the
/// images says that some are dropped.
fn ltc(value: &str) -> Option<String> {
    let raw = u32::from_str_radix(value, 16).ok()?;
    if value.len() != 8 {
        return None;
    }
    let pair = |shift: u32, mask: u32| {
        let two = raw >> shift & mask;
        (two & 0xf <= 9).then_some(two)
    };
    let (images, seconds) = (pair(24, 0x3f)?, pair(16, 0x7f)?);
    let (minutes, hours) = (pair(8, 0x7f)?, pair(0, 0x3f)?);
    let mark = if raw & 0x4000_0000 != 0 { ';' } else { ':' };
    Some(format!(
        "{hours:02x}:{minutes:02x}:{seconds:02x}{mark}{images:02x}"
    ))
}

fn p2(around: &[&str], element: &Element, facts: &mut ClipFacts) {
    let within = around.last().copied().unwrap_or_default();
    match (within, element.name) {
        ("ClipContent", "Duration") => {
            facts.frames = element.text().and_then(|n| n.parse().ok());
        }
        ("Video", "StartTimecode") => facts.timecode = element.text(),
        ("Video", "FrameRate") => facts.rate = element.text().and_then(|v| rate(&v)),
        ("ClipMetadata", "UserClipName") => facts.clip = element.text(),
        ("Device", "Manufacturer") => facts.make = element.text(),
        ("Device", "ModelName") => facts.model = element.text(),
        ("Shoot", "StartDate") => facts.recorded = element.text().and_then(|v| date(&v)),
        ("Scenario", "SceneNo.") => facts.scene = element.text(),
        ("Scenario", "TakeNo.") => facts.take = element.text(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_beside_a_clip_of_sony() {
        let facts = read(
            br#"<?xml version="1.0" encoding="UTF-8"?>
<!-- <Device modelName="No"/> -->
<nrt:NonRealTimeMeta xmlns:nrt="urn:schemas-professionalDisc:nonRealTimeMeta:ver.2.00">
  <Duration value="250"/>
  <LtcChangeTable tcFps="25" halfStep="false">
    <LtcChange frameCount="0" value="17305719" status="increment"/>
    <LtcChange frameCount="249" value="16405719" status="end"/>
  </LtcChangeTable>
  <CreationDate value="2026-08-15T19:57:30+02:00"/>
  <VideoFormat>
    <VideoFrame videoCodec="AVC_3840_2160_HP@L51" captureFps="100.00p" formatFps="25.00p"/>
    <VideoLayout pixel="3840" numOfVerticalLine="2160" aspectRatio="16:9"/>
  </VideoFormat>
  <Device manufacturer="Sony" modelName="ILME-FX3" serialNo="0000000"/>
  <Lens modelName='FE 24-70mm F2.8 GM &amp; co'/>
  <AcquisitionRecord><Group name="CameraUnitMetadataSet">
    <Item name="CaptureGammaEquation" value="s-log3-cine"/>
    <Item name="CaptureColorPrimaries" value="s-gamut3-cine"/>
  </Group><Group name="ExifGPS"><Item name="Latitude" value="0:0:0"/></Group></AcquisitionRecord>
</nrt:NonRealTimeMeta>"#,
        );
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            facts,
            ClipFacts {
                make: some("Sony"),
                model: some("ILME-FX3"),
                recorded: some("2026-08-15T19:57:30"),
                timecode: some("19:57:30:17"),
                frames: Some(250),
                rate: Rate::new(25, 1),
                sensor_rate: Rate::new(100, 1),
                width: Some(3840),
                height: Some(2160),
                codec: some("H.264"),
                lens: some("FE 24-70mm F2.8 GM & co"),
                gamma: some("S-Log3"),
                gamut: some("S-Gamut3.Cine"),
                ..ClipFacts::default()
            }
        );
        assert_eq!(ltc("42305719").as_deref(), Some("19:57:30;02"));
        assert_eq!(ltc("1730571f"), None);
        assert_eq!(rate("59.94i"), Rate::new(30_000, 1001));
    }

    #[test]
    fn a_clip_of_p2() {
        let facts = read(
            b"<P2Main xmlns=\"urn:schemas-Professional-Plug-in:P2:ClipMetadata:v3.1\"><ClipContent>
<ClipName>0001AB</ClipName><Duration>500</Duration><EditUnit>1/25</EditUnit>
<EssenceList><Video><Codec Class=\"100\">AVC-I_1080/25p</Codec><FrameRate>25p</FrameRate>
<StartTimecode>01:02:03:04</StartTimecode></Video><Audio><StartTimecode>x</StartTimecode></Audio></EssenceList>
<ClipMetadata><UserClipName>A001C002</UserClipName>
<Device><Manufacturer>Panasonic</Manufacturer><SerialNo.>X</SerialNo.><ModelName>AU-V35</ModelName></Device>
<Shoot><StartDate>2026-08-15T10:12:00+02:00</StartDate><Location><Latitude>N1</Latitude></Location></Shoot>
<Scenario><SceneNo.>12</SceneNo.><TakeNo.>3</TakeNo.></Scenario></ClipMetadata></ClipContent></P2Main>",
        );
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            facts,
            ClipFacts {
                make: some("Panasonic"),
                model: some("AU-V35"),
                clip: some("A001C002"),
                scene: some("12"),
                take: some("3"),
                recorded: some("2026-08-15T10:12:00"),
                timecode: some("01:02:03:04"),
                frames: Some(500),
                rate: Rate::new(25, 1),
                ..ClipFacts::default()
            }
        );
    }

    #[test]
    fn a_broken_document_gives_what_it_can() {
        for xml in [
            "",
            "<",
            "<a",
            "<a b",
            "<a b=",
            "<a b='",
            "</a></a>",
            "<!--",
            "<?",
            "<![CDATA[<a>",
            "<NonRealTimeMeta><Device modelName=\u{e9}/><Lens modelName=\"",
            "<é é=é/>",
            "<:/>",
        ] {
            assert_eq!(read(xml.as_bytes()), ClipFacts::default(), "{xml}");
        }
        assert_eq!(read(&vec![b'<'; 100_000]), ClipFacts::default());
        assert_eq!(read(&b"<a>".repeat(100_000)), ClipFacts::default());
        read(b"\xff\xfe<\0a\0>\0");
    }
}

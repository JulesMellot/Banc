//! The clips of a project: the list to search in, and the pictures.
//!
//! The page plays a clip through an address of its own (`banc-clip:`), which
//! leads to the rushes and the proxies of the projects and to nothing else:
//! it takes the name of a project and a path in it, never a path of the
//! disk. The file goes to the page as it is, piece by piece: what the web
//! view cannot read, it does not show.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use banc_platform::volume;
use banc_proto::folders::{Layout, LAYOUT};
use banc_proto::project::{valid_name, valid_path, Class, LOCAL_DIR};
use banc_proto::proxies::is_movie;
use serde_json::{json, Value};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{Runtime, UriSchemeContext, UriSchemeResponder};

use crate::error::{CommandError, CommandResult};
use crate::project::{run, run_with};

pub const SCHEME: &str = "banc-clip";

/// Longest piece in one answer. The web view asks for the next one.
const PIECE: u64 = 1 << 20;

/// Every clip, with what it is found by.
#[tauri::command]
pub async fn project_clips(name: String) -> CommandResult<Value> {
    let args = ["clips", "--", &name].map(str::to_owned);
    run("project", args.to_vec(), "clips", |_| {}).await
}

/// What a person says of a clip.
#[tauri::command]
pub async fn clip_note(
    name: String,
    path: String,
    good: bool,
    text: String,
) -> CommandResult<Value> {
    let said = json!({ "path": path, "good": good, "text": text });
    let args = ["note", "--", &name].map(str::to_owned);
    let input = Some(said.to_string());
    run_with("project", args.to_vec(), input, "noted", |_| {}).await
}

/// Shows a clip in the file manager.
#[tauri::command]
pub async fn clip_show(name: String, path: String) -> CommandResult<()> {
    let show = move || {
        let volume = Path::new(volume::path());
        let missing = |error| CommandError::new("clip_missing", error);
        open(volume, &format!("{name}/{path}")).map_err(missing)?;
        let file = path
            .split('/')
            .fold(volume.join(name), |at, part| at.join(part));
        banc_platform::machine::show_file(&file).map_err(|e| CommandError::new("clip_not_shown", e))
    };
    tokio::task::spawn_blocking(show)
        .await
        .map_err(|e| CommandError::new("internal", e))?
}

pub fn serve<R: Runtime>(
    context: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    if context.webview_label() != "main" {
        return responder.respond(empty(StatusCode::FORBIDDEN));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let range = request.headers().get(header::RANGE);
        let range = range.and_then(|range| range.to_str().ok());
        let volume = PathBuf::from(volume::path());
        responder.respond(answer(&volume, request.uri().path(), range));
    });
}

fn empty(status: StatusCode) -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    *response.status_mut() = status;
    response
}

/// Opens `<project>/<path in the project>` if it is a rush or a proxy.
fn open(volume: &Path, path: &str) -> std::io::Result<File> {
    let refused = || std::io::Error::from(std::io::ErrorKind::InvalidInput);
    let (project, inside) = path.split_once('/').ok_or_else(refused)?;
    if !valid_name(project) || !valid_path(inside) || !is_movie(inside) {
        return Err(refused());
    }
    let layout = std::fs::read_to_string(volume.join(project).join(LOCAL_DIR).join(LAYOUT));
    // Without a word, it is a classic one.
    let layout: Layout = layout
        .ok()
        .and_then(|name| name.parse().ok())
        .unwrap_or_default();
    if !matches!(layout.class_of(inside), Class::Original | Class::Proxy) {
        return Err(refused());
    }
    volume::open_file(volume, path)
}

fn answer(volume: &Path, address: &str, range: Option<&str>) -> Response<Vec<u8>> {
    let path = address.strip_prefix('/').unwrap_or(address);
    let Ok(path) = percent_encoding::percent_decode_str(path).decode_utf8() else {
        return empty(StatusCode::BAD_REQUEST);
    };
    let Ok(mut file) = open(volume, &path) else {
        return empty(StatusCode::NOT_FOUND);
    };
    piece(&mut file, &path, range).unwrap_or_else(|_| empty(StatusCode::INTERNAL_SERVER_ERROR))
}

fn piece(file: &mut File, path: &str, range: Option<&str>) -> std::io::Result<Response<Vec<u8>>> {
    let size = file.metadata()?.len();
    let Some((start, end)) = wanted(range.unwrap_or("bytes=0-"), size) else {
        let mut response = empty(StatusCode::RANGE_NOT_SATISFIABLE);
        if let Ok(value) = format!("bytes */{size}").parse() {
            response.headers_mut().insert(header::CONTENT_RANGE, value);
        }
        return Ok(response);
    };
    let mut bytes = Vec::with_capacity((end - start) as usize);
    file.seek(SeekFrom::Start(start))?;
    file.take(end - start).read_to_end(&mut bytes)?;
    let response = Response::builder()
        .status(StatusCode::PARTIAL_CONTENT)
        .header(header::CONTENT_TYPE, kind(path))
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-store")
        .header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{}/{size}", end - 1),
        )
        .body(bytes);
    response.map_err(std::io::Error::other)
}

/// The first and the last byte asked for, the last one excluded, one
/// [`PIECE`] at most. `None` for what the file does not have.
fn wanted(range: &str, size: u64) -> Option<(u64, u64)> {
    // Several ranges at once: no player asks for that.
    let (from, to) = range.trim().strip_prefix("bytes=")?.split_once('-')?;
    let (start, end) = match (from, to) {
        ("", last) => (size.saturating_sub(last.parse().ok()?), size),
        (from, "") => (from.parse().ok()?, size),
        (from, to) => (from.parse().ok()?, to.parse::<u64>().ok()?.checked_add(1)?),
    };
    let end = end.min(size).min(start.saturating_add(PIECE));
    (start < end).then_some((start, end))
}

fn kind(path: &str) -> &'static str {
    let end = path.rsplit_once('.').map_or("", |(_, end)| end);
    match end.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIP: &str = "/Film/Rushes/D01/CamA/Proxy/A%20001.mp4";

    fn volume() -> tempfile::TempDir {
        let volume = tempfile::tempdir().unwrap();
        let write = |path: &str, content: &[u8]| {
            let path = volume.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        };
        write("Film/Rushes/D01/CamA/Proxy/A 001.mp4", b"0123456789");
        write("Film/Rushes/D01/CamA/notes.txt", b"text");
        write("Film/Exports/v1.mov", b"export");
        write("Film/.banc/index.json", b"{}");
        write("Numbered/01_RUSHES/A.mov", b"rush");
        write("Numbered/.banc/layout", b"numbered");
        write("outside.mov", b"outside");
        volume
    }

    #[test]
    fn a_clip_comes_piece_by_piece() {
        let volume = volume();
        let ask = |range| answer(volume.path(), CLIP, range);
        let whole = ask(None);
        assert_eq!(whole.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(whole.body(), b"0123456789");
        assert_eq!(whole.headers()[header::CONTENT_TYPE], "video/mp4");
        let part = ask(Some("bytes=2-4"));
        assert_eq!(part.body(), b"234");
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 2-4/10");
        let after = ask(Some("bytes=10-"));
        assert_eq!(after.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(after.headers()[header::CONTENT_RANGE], "bytes */10");
    }

    #[test]
    fn nothing_else_goes_through() {
        let volume = volume();
        let status = |path: &str| answer(volume.path(), path, None).status();
        assert_eq!(status(CLIP), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            status("/Numbered/01_RUSHES/A.mov"),
            StatusCode::PARTIAL_CONTENT
        );
        for path in [
            "/Film/Rushes/D01/CamA/notes.txt",
            "/Film/Exports/v1.mov",
            "/Film/.banc/index.json",
            "/Film/../outside.mov",
            "/Film/Rushes/..%2F..%2Foutside.mov",
            "/outside.mov",
            "/%2Fetc%2Fpasswd",
            "/Film/Rushes/D01/CamA/A 002.mp4",
            "",
        ] {
            assert_eq!(status(path), StatusCode::NOT_FOUND, "{path}");
        }
        assert_eq!(status("/%FF"), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn only_ranges_of_the_file_are_read() {
        for (range, expected) in [
            ("bytes=0-", Some((0, 10))),
            ("bytes=0-1", Some((0, 2))),
            ("bytes=8-99", Some((8, 10))),
            ("bytes=-3", Some((7, 10))),
            ("bytes=-99", Some((0, 10))),
            ("bytes=5-2", None),
            ("bytes=10-10", None),
            ("bytes=-0", None),
            ("bytes=0-1,4-5", None),
            ("bytes=0-18446744073709551615", None),
            ("items=0-1", None),
            ("", None),
        ] {
            assert_eq!(wanted(range, 10), expected, "{range}");
        }
        assert_eq!(wanted("bytes=0-", 0), None);
        assert_eq!(wanted("bytes=5-", u64::MAX), Some((5, 5 + PIECE)));
    }
}

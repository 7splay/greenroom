//! Shows saved captures in the window, which can't read files itself. It asks for a capture by its
//! id, so all it can get are files that Greenroom saved for the signed-in account.

use crate::background::MAIN;
use crate::commands::AppState;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, UriSchemeContext, UriSchemeResponder, Wry};
use url::form_urlencoded;

/// Addresses start with this. The content security policy has to allow it.
pub const SCHEME: &str = "saved";
/// Videos are read in pieces of at most this size.
const PIECE: u64 = 1024 * 1024;
/// Pictures are sent as a whole, unless they are larger than this.
const WHOLE: u64 = 64 * 1024 * 1024;

/// What there is to see of a saved capture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// The file itself.
    File,
    /// Its small picture.
    Picture,
}

impl Part {
    const ALL: [Self; 2] = [Self::File, Self::Picture];

    fn path(self) -> &'static str {
        match self {
            Self::File => "/file",
            Self::Picture => "/picture",
        }
    }
}

/// Where the window finds a part of a saved capture.
pub fn address(part: Part, id: &str) -> String {
    // Windows can only load pages from custom addresses that look like a web site.
    let origin = if cfg!(windows) {
        format!("http://{SCHEME}.localhost")
    } else {
        format!("{SCHEME}://localhost")
    };
    let id: String = form_urlencoded::byte_serialize(id.as_bytes()).collect();
    format!("{origin}{}?id={id}", part.path())
}

/// The opposite of `address`.
fn asked_for(path: &str, query: Option<&str>) -> Option<(Part, String)> {
    let part = Part::ALL.into_iter().find(|part| part.path() == path)?;
    let (_, id) = form_urlencoded::parse(query?.as_bytes()).find(|(name, _)| name == "id")?;
    Some((part, id.into_owned()))
}

/// Answers the window. Pages from the internet get nothing.
pub fn answer(context: UriSchemeContext<'_, Wry>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let trusted = context.webview_label() == MAIN;
    let app = context.app_handle().clone();
    // Reading can take a while, because the file may be on a slow drive.
    tauri::async_runtime::spawn_blocking(move || {
        let found = trusted.then(|| find(&app, &request)).flatten();
        responder.respond(found.unwrap_or_else(|| status(StatusCode::NOT_FOUND)));
    });
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    let mut response = Response::default();
    *response.status_mut() = code;
    response
}

fn find(app: &AppHandle, request: &Request<Vec<u8>>) -> Option<Response<Vec<u8>>> {
    let (part, id) = asked_for(request.uri().path(), request.uri().query())?;
    let transfers = &app.state::<AppState>().transfers;
    match part {
        Part::File => {
            let files = transfers.files(std::slice::from_ref(&id))?;
            let range = request.headers().get(header::RANGE);
            read(files.first()?, range.and_then(|range| range.to_str().ok()))
        }
        Part::Picture => Response::builder()
            .header(header::CONTENT_TYPE, "image/jpeg")
            .body(transfers.picture_of(&id)?)
            .ok(),
    }
}

fn content_type(file: &Path) -> &'static str {
    match file.extension().and_then(|extension| extension.to_str()) {
        Some("mp4") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "application/octet-stream",
    }
}

/// The first and last byte of the piece that a player asks for, like `bytes=0-1`, `bytes=500-` or
/// `bytes=-500`. It gets less when it wants a lot at once, and asks for the rest later.
fn piece(range: &str, length: u64) -> Option<(u64, u64)> {
    let last = length.checked_sub(1)?;
    let (start, end) = match range.strip_prefix("bytes=")?.split_once('-')? {
        ("", count) => (length.saturating_sub(count.parse().ok()?), last),
        (start, "") => (start.parse().ok()?, last),
        (start, end) => (start.parse().ok()?, end.parse::<u64>().ok()?.min(last)),
    };
    (start <= end).then(|| (start, end.min(start + (PIECE - 1))))
}

/// The file, or the piece of it that was asked for.
fn read(path: &Path, range: Option<&str>) -> Option<Response<Vec<u8>>> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, content_type(path))
        .header(header::ACCEPT_RANGES, "bytes");
    let (start, count) = match range.map(|range| piece(range, length)) {
        Some(Some((start, end))) => {
            response = response
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{length}"));
            (start, end - start + 1)
        }
        Some(None) => {
            let response = response.status(StatusCode::RANGE_NOT_SATISFIABLE);
            let length = format!("bytes */{length}");
            return response
                .header(header::CONTENT_RANGE, length)
                .body(Vec::new())
                .ok();
        }
        None if length > WHOLE => return Some(status(StatusCode::PAYLOAD_TOO_LARGE)),
        None => (0, length),
    };
    let mut body = Vec::with_capacity(usize::try_from(count).ok()?);
    file.seek(SeekFrom::Start(start)).ok()?;
    file.take(count).read_to_end(&mut body).ok()?;
    response.body(body).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_leads_back_to_its_capture() {
        for id in ["gameclips:0a-1b", "a&id=b#c d/é"] {
            for part in Part::ALL {
                let url = url::Url::parse(&address(part, id)).unwrap();
                assert_eq!(asked_for(url.path(), url.query()), Some((part, id.into())));
            }
        }
        assert_eq!(asked_for("/tokens.json", Some("id=a")), None);
        assert_eq!(asked_for("/file", Some("path=a")), None);
        assert_eq!(asked_for("/file", None), None);
    }

    #[test]
    fn a_player_gets_the_piece_it_asks_for() {
        assert_eq!(piece("bytes=0-1", 10), Some((0, 1)));
        assert_eq!(piece("bytes=4-", 10), Some((4, 9)));
        assert_eq!(piece("bytes=4-99", 10), Some((4, 9)));
        assert_eq!(piece("bytes=-3", 10), Some((7, 9)));
        assert_eq!(piece("bytes=-99", 10), Some((0, 9)));
        // Large files don't have to fit into memory.
        assert_eq!(piece("bytes=5-", 1 << 40), Some((5, 4 + PIECE)));
        for wrong in [
            "bytes=10-",
            "bytes=3-2",
            "bytes=-0",
            "bytes=a-b",
            "bytes=0-1,4-5",
            "0-1",
            "",
        ] {
            assert_eq!(piece(wrong, 10), None, "{wrong}");
        }
        assert_eq!(piece("bytes=0-", 0), None);
    }

    #[test]
    fn answers_like_a_web_server() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        std::fs::write(&path, b"0123456789").unwrap();
        let ask = |range| {
            let response = read(&path, range).unwrap();
            let header = |name| {
                response
                    .headers()
                    .get(name)
                    .map(|value| value.to_str().unwrap().to_owned())
            };
            (
                response.status().as_u16(),
                header(header::CONTENT_RANGE),
                String::from_utf8(response.body().clone()).unwrap(),
            )
        };
        assert_eq!(ask(None), (200, None, "0123456789".into()));
        assert_eq!(
            ask(Some("bytes=2-4")),
            (206, Some("bytes 2-4/10".into()), "234".into())
        );
        assert_eq!(
            ask(Some("bytes=10-")),
            (416, Some("bytes */10".into()), String::new())
        );
        assert_eq!(
            read(&path, None).unwrap().headers()[header::CONTENT_TYPE],
            "video/mp4"
        );
        assert!(read(&dir.path().join("gone.mp4"), None).is_none());
    }
}

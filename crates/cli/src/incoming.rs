//! What `backbone serve` checks before a request gets any further: the key, the size, the shape of
//! the JSON and the size of pictures. The largest danger is memory, because the model has most of it.

use crate::files;
use axum::{body::Body, http::HeaderMap, http::header};
use base64::{
    Engine,
    alphabet::STANDARD,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};
use std::{
    ffi::OsString,
    hint::black_box,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio_stream::StreamExt;

pub const KEY_VARIABLE: &str = "BACKBONE_API_KEY";

/// Another program on this computer can try many thousand keys per second.
const SHORTEST_KEY: usize = 16;

/// The key from a file or from the environment, or `None` when nobody asked for one. A key that
/// cannot be used is an error, because the person believes that the address is locked.
pub fn key(file: Option<&Path>, variable: Option<OsString>) -> Result<Option<String>, String> {
    let (text, source) = match (file, variable) {
        (Some(file), _) => {
            let name = file.display().to_string();
            let text =
                files::read_text(file).map_err(|e| format!("could not read the key in {name}: {e}"))?;
            (text, name)
        }
        (None, Some(text)) => (text.to_string_lossy().into_owned(), KEY_VARIABLE.into()),
        (None, None) => return Ok(None),
    };
    let key = text.trim();
    let problem = match () {
        () if key.is_empty() => "it is empty".into(),
        // Only these can be sent in a header.
        () if !key.bytes().all(|b| b.is_ascii_graphic()) => {
            "it has to be one word of plain letters, digits and signs, without spaces".into()
        }
        () if key.len() < SHORTEST_KEY => format!("it has to have at least {SHORTEST_KEY} characters"),
        () => return Ok(Some(key.into())),
    };
    Err(format!("the key in {source} cannot be used: {problem}"))
}

/// Says so when other users of this computer can read the key. Windows keeps a person's own folders
/// closed by itself.
#[cfg(unix)]
pub fn warn_about_readers(file: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if std::fs::metadata(file).is_ok_and(|m| m.permissions().mode() & 0o077 != 0) {
        let name = file.display();
        crate::progress::say(format_args!(
            "Other users of this computer may read the key. To stop that: chmod 600 {name}"
        ));
    }
}

#[cfg(not(unix))]
pub fn warn_about_readers(_: &Path) {}

/// Whether a request carries the key, once. Programs made for Anthropic's API send it as `x-api-key`.
pub fn has_key(headers: &HeaderMap, key: &str) -> bool {
    let mut plain = headers.get_all("x-api-key").iter();
    if let (Some(sent), None) = (plain.next(), plain.next())
        && same(sent.as_bytes(), key.as_bytes())
    {
        return true;
    }
    let mut sent = headers.get_all(header::AUTHORIZATION).iter();
    let (Some(value), None) = (sent.next(), sent.next()) else { return false };
    match value.as_bytes().split_at_checked("Bearer ".len()) {
        Some((scheme, sent)) => scheme.eq_ignore_ascii_case(b"Bearer ") && same(sent, key.as_bytes()),
        None => false,
    }
}

/// Takes the same time wherever the first difference is. Only the length can be measured.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |all, (a, b)| black_box(all | (a ^ b))) == 0
}

/// Why a request was refused: an HTTP status and a message for a person.
type Refused = (u16, String);

/// How much of requests may be in memory, and how long one may be silent.
#[derive(Clone)]
pub struct Limits {
    /// For one request. Enough for a few photos.
    pub one: usize,
    /// For all that arrive, wait or are answered.
    pub all: usize,
    pub silence: Duration,
    held: Arc<AtomicUsize>,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { one: 64 << 20, all: 128 << 20, silence: Duration::from_secs(30), held: Arc::default() }
    }
}

/// The part of a request in the total, until it is dropped.
#[derive(Debug)]
pub struct Hold {
    held: Arc<AtomicUsize>,
    bytes: usize,
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.held.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

impl Limits {
    /// Reads a request. A program that stops in the middle does not keep its part for ever.
    pub async fn take(&self, headers: &HeaderMap, body: Body) -> Result<(Vec<u8>, Hold), Refused> {
        let too_large = || (413, format!("the request is larger than {} MiB", self.one >> 20));
        let announced = headers.get(header::CONTENT_LENGTH).and_then(|l| l.to_str().ok()?.parse().ok());
        if announced.is_some_and(|l: usize| l > self.one) {
            return Err(too_large());
        }
        let mut hold = Hold { held: self.held.clone(), bytes: 0 };
        let (mut bytes, mut pieces) = (Vec::new(), body.into_data_stream());
        loop {
            let piece = tokio::time::timeout(self.silence, pieces.next()).await.map_err(|_| {
                (408, format!("nothing more of the request came for {} seconds", self.silence.as_secs()))
            })?;
            let Some(piece) = piece else { return Ok((bytes, hold)) };
            let piece = piece.map_err(|e| (400, format!("the request broke off: {e}")))?;
            if bytes.len() + piece.len() > self.one {
                return Err(too_large());
            }
            hold.bytes += piece.len();
            if self.held.fetch_add(piece.len(), Ordering::Relaxed) + piece.len() > self.all {
                return Err((429, "too many large requests at the same time. Try again later".into()));
            }
            bytes.extend_from_slice(&piece);
        }
    }
}

/// Each value of a JSON text takes 32 bytes or more in memory, although it may be two characters.
/// The longest useful list is `logit_bias` with a few hundred thousand.
const MOST_VALUES: usize = 1_000_000;

/// Refuses a JSON text that would take far more memory than its length.
pub fn check_values(json: &[u8]) -> Result<(), Refused> {
    let (mut values, mut in_text, mut escaped) = (0, false, false);
    for byte in json {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if in_text => escaped = true,
            b'"' => in_text = !in_text,
            b',' | b'[' | b'{' if !in_text => values += 1,
            _ => {}
        }
    }
    match values > MOST_VALUES {
        true => Err((413, format!("the request has more than {MOST_VALUES} values"))),
        false => Ok(()),
    }
}

/// For all pictures of a request. They take 3 bytes per pixel in the engine before it makes them
/// smaller, and a PNG of a few kilobytes can have billions of them.
const MOST_PIXELS: u64 = 100_000_000;

/// Counts the pixels of the pictures in one request.
#[derive(Default)]
pub struct Pictures {
    pixels: u64,
}

impl Pictures {
    /// Checks a `data:` URL. Anything but the four kinds that the engine is meant to read is refused.
    pub fn add(&mut self, url: &str) -> Result<(), Refused> {
        // Some programs leave the padding out.
        let config = GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent);
        let bytes = url
            .split_once(',')
            .filter(|(kind, _)| kind.ends_with(";base64"))
            .and_then(|(_, data)| GeneralPurpose::new(&STANDARD, config).decode(data).ok());
        let Some((width, height)) = bytes.and_then(|b| size(&b)) else {
            return Err((400, "a picture has to be a PNG, JPEG, BMP or GIF file in base64".into()));
        };
        self.pixels = self.pixels.saturating_add(u64::from(width) * u64::from(height));
        if self.pixels > MOST_PIXELS {
            let (has, most) = (self.pixels / 1_000_000, MOST_PIXELS / 1_000_000);
            let e = format!(
                "the pictures in this request have {has} million pixels, and Backbone takes up to {most} million. Send smaller ones"
            );
            return Err((400, e));
        }
        Ok(())
    }
}

/// Width and height, as the file says.
fn size(file: &[u8]) -> Option<(u32, u32)> {
    let bytes = |at: usize, n: usize| file.get(at..at + n);
    let little = |at, n| Some(bytes(at, n)?.iter().rev().fold(0, |v, b| v << 8 | u32::from(*b)));
    let big = |at, n| Some(bytes(at, n)?.iter().fold(0, |v, b| v << 8 | u32::from(*b)));
    match file {
        [0x89, b'P', b'N', b'G', ..] => Some((big(16, 4)?, big(20, 4)?)),
        [b'G', b'I', b'F', b'8', ..] => Some((little(6, 2)?, little(8, 2)?)),
        // The oldest kind has a shorter header. A negative height means from top to bottom.
        [b'B', b'M', ..] if little(14, 4)? == 12 => Some((little(18, 2)?, little(20, 2)?)),
        [b'B', b'M', ..] => {
            Some(((little(18, 4)? as i32).unsigned_abs(), (little(22, 4)? as i32).unsigned_abs()))
        }
        [0xff, 0xd8, 0xff, ..] => {
            let mut at = 2;
            loop {
                match (*file.get(at)?, *file.get(at + 1)?) {
                    // Any number of these may stand before a marker.
                    (0xff, 0xff) => at += 1,
                    // The size is in the segment that describes the picture.
                    (0xff, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) => {
                        return Some((big(at + 7, 2)?, big(at + 5, 2)?));
                    }
                    (0xff, 0x01 | 0xd0..=0xd8) => at += 2,
                    (0xff, 0xd9 | 0xda) => return None,
                    (0xff, _) => at += 2 + big(at + 2, 2)?.max(2) as usize,
                    _ => return None,
                }
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::prelude::BASE64_STANDARD;
    use tokio_stream::wrappers::UnboundedReceiverStream;

    const KEY: &str = "0123456789abcdef";

    #[test]
    fn a_key_is_one_word_from_a_file_or_the_environment() {
        let variable = |text: &str| key(None, Some(text.into()));
        assert_eq!(key(None, None), Ok(None));
        assert_eq!(variable(KEY), Ok(Some(KEY.into())));
        for bad in ["", "  \n", "short", "sixteen letters with spaces", "0123456789abcdef\n0123456789abcdef"]
        {
            let e = variable(bad).unwrap_err();
            assert!(e.contains(KEY_VARIABLE), "{e}");
        }
        assert!(variable("schl\u{fc}ssel-schl\u{fc}ssel").is_err(), "a header cannot carry it safely");

        let file = std::env::temp_dir().join(format!("backbone-key-{}", std::process::id()));
        // As Windows PowerShell 5 writes it with `>`.
        let wide = format!("\u{feff}{KEY}\r\n").encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
        std::fs::write(&file, wide).unwrap();
        assert_eq!(key(Some(&file), Some("another key".into())), Ok(Some(KEY.into())), "the file counts");
        std::fs::remove_file(&file).unwrap();
        assert!(key(Some(&file), Some(KEY.into())).is_err(), "a missing file is not ignored");
    }

    #[test]
    fn only_the_whole_key_opens() {
        let with = |values: &[&str]| {
            let mut headers = HeaderMap::new();
            values.iter().for_each(|v| _ = headers.append(header::AUTHORIZATION, v.parse().unwrap()));
            has_key(&headers, KEY)
        };
        assert!(with(&["Bearer 0123456789abcdef"]) && with(&["bearer 0123456789abcdef"]));
        for wrong in ["", "Bearer", "Bearer ", "Bearer 0123456789abcde", "Bearer 0123456789abcdeF", KEY] {
            assert!(!with(&[wrong]), "{wrong}");
        }
        assert!(!with(&["Bearer 0123456789abcdef0"]) && !with(&["Bearer  0123456789abcdef"]));
        assert!(!with(&[]) && !with(&["Bearer 0123456789abcdef", "Bearer 0123456789abcdef"]));
        let plain = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("x-api-key", value.parse().unwrap());
            // Claude Code can send another one beside it.
            headers.insert(header::AUTHORIZATION, "Bearer other".parse().unwrap());
            has_key(&headers, KEY)
        };
        assert!(plain(KEY) && !plain("Bearer 0123456789abcdef") && !plain(""));
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap()
    }

    #[test]
    fn requests_share_a_limit_and_give_their_part_back() {
        let limits = Limits { one: 100, all: 150, ..Default::default() };
        let take =
            |bytes: usize| runtime().block_on(limits.take(&HeaderMap::new(), Body::from(vec![b'x'; bytes])));
        assert_eq!(take(101).unwrap_err().0, 413);
        let first = take(100).unwrap();
        assert_eq!(first.0.len(), 100);
        assert_eq!(take(51).unwrap_err().0, 429);
        let second = take(50).unwrap();
        drop(first);
        assert!(take(100).is_ok());
        drop(second);
        assert_eq!(limits.held.load(Ordering::Relaxed), 0);
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_LENGTH, 101.into());
        let empty = runtime().block_on(limits.take(&headers, Body::empty()));
        assert_eq!(empty.unwrap_err().0, 413, "refused before it is read");
    }

    #[test]
    fn a_request_that_stops_in_the_middle_is_given_up() {
        let limits = Limits { silence: Duration::from_millis(50), ..Default::default() };
        let (send, receive) = tokio::sync::mpsc::unbounded_channel::<Result<Vec<u8>, std::io::Error>>();
        send.send(Ok(b"{\"mess".to_vec())).unwrap();
        let body = Body::from_stream(UnboundedReceiverStream::new(receive));
        assert_eq!(runtime().block_on(limits.take(&HeaderMap::new(), body)).unwrap_err().0, 408);
        assert_eq!(limits.held.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn many_small_values_are_counted_and_text_is_not() {
        let list = |n| format!("[{}0]", "0,".repeat(n));
        assert!(check_values(list(MOST_VALUES - 1).as_bytes()).is_ok());
        assert_eq!(check_values(list(MOST_VALUES).as_bytes()).unwrap_err().0, 413);
        let text = format!(r#"{{"a":"\"{}"}}"#, "[,{".repeat(MOST_VALUES));
        assert!(check_values(text.as_bytes()).is_ok());
    }

    fn url(file: &[u8]) -> String {
        format!("data:image/png;base64,{}", BASE64_STANDARD.encode(file))
    }

    #[test]
    fn the_size_is_read_from_the_file_itself() {
        let png = [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &[0, 0, 1, 0], &[0, 0, 0, 5]].concat();
        assert_eq!(size(&png), Some((256, 5)));
        assert_eq!(size(b"GIF89a\x02\x01\x03\0"), Some((258, 3)));
        let bmp = |header: u8, rest: &[u8]| [b"BM".as_slice(), &[0; 12], &[header, 0, 0, 0], rest].concat();
        assert_eq!(size(&bmp(40, &[7, 0, 0, 0, 0xfe, 0xff, 0xff, 0xff])), Some((7, 2)), "upside down");
        assert_eq!(size(&bmp(12, &[7, 0, 9, 0])), Some((7, 9)));
        // A segment that hides another marker, a filler byte, and then the size.
        let jpeg = b"\xff\xd8\xff\xe1\x00\x06\xff\xc0\x11\x11\xff\xff\xc2\x00\x11\x08\x01\x02\x03\x04";
        assert_eq!(size(jpeg), Some((0x304, 0x102)));
        for file in [png, bmp(40, &[7; 8]), jpeg.to_vec()] {
            for end in 0..file.len() {
                // Cut anywhere, it must not fail in another way.
                assert_eq!(size(&file[..end]), None, "{end}");
            }
        }
        assert_eq!(size(b"\xff\xd8\xff\xda\x00\x02"), None);
    }

    #[test]
    fn all_pictures_of_a_request_count_together() {
        let png = |side: u32| {
            let side = side.to_be_bytes();
            url(&[b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &side, &side].concat())
        };
        let mut pictures = Pictures::default();
        assert_eq!(pictures.add(&png(8000)), Ok(()));
        assert_eq!(pictures.add(&png(6000)), Ok(()));
        assert!(pictures.add(&png(1000)).unwrap_err().1.contains("101 million pixels"));
        assert!(Pictures::default().add(&png(u32::MAX)).is_err());
        assert!(Pictures::default().add(png(9).trim_end_matches('=')).is_ok(), "without padding");
        for bad in
            ["data:", "data:,", "data:image/png;base64,", "data:image/png;base64,%%", "data:image/png,AA"]
        {
            assert_eq!(Pictures::default().add(bad).unwrap_err().0, 400, "{bad}");
        }
    }
}

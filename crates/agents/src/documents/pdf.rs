//! hayro reads the PDF and says which letters are where. This puts them into lines.
//!
//! hayro is written for damaged and hostile files, with two gaps that matter here: it unpacks a stream of any
//! size, and it cannot be stopped. `defuse` closes the first before hayro sees the file. For the second, `Letters`
//! unwinds out of it.

use super::Text;
use flate2::{Decompress, FlushDecompress, Status};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache,
    InterpreterSettings, SoftMask,
    font::{Glyph, GlyphRun},
    hayro_cmap::{BfString, WritingMode},
    hayro_syntax::{
        Filter, Pdf,
        object::{Array, Dict, FromBytes, MaybeRef, Name, Object, Stream},
        page,
    },
    interpret_page,
    kurbo::{Affine, BezPath, Point, Rect, Vec2},
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    time::Instant,
};

/// The largest real page description that came up while choosing this was 53 MB, for a chart.
const MAX_STREAM: usize = 64 << 20;
/// A form can hold itself, and hayro follows that 50 levels deep with every level in memory.
const MAX_FORM: usize = 8 << 20;
const MAX_STREAMS: usize = 256 << 20;

pub fn text(mut bytes: Vec<u8>) -> Option<String> {
    let mut text = Text::new();
    let lost = defuse(&mut bytes, text.end)?;
    // Also fails for a file that needs a password.
    let pdf = Pdf::new(bytes).ok()?;
    let (pages, cache) = (pdf.pages(), InterpreterCache::new());
    let (mut room, mut any) = (MAX_STREAMS, false);
    for (number, page) in pages.iter().enumerate() {
        // hayro keeps the unpacked text of every page, and pages can share it.
        let size = page_size(page, room);
        text.cut |= size > room;
        if text.stop() {
            break;
        }
        room -= size;
        if pages.len() > 1 {
            text.push(&format!("[page {}]\n", number + 1));
        }
        let mut letters = Letters { text: &mut text, last: None, run: None, any: false };
        let mut context =
            Context::new(Affine::IDENTITY, Rect::ZERO, &cache, pdf.xref(), InterpreterSettings::default());
        let done = catch_unwind(AssertUnwindSafe(|| interpret_page(page, &mut context, &mut letters)));
        let found = letters.any;
        any |= found;
        text.cut |= done.is_err();
        if !found && pages.len() > 1 {
            text.push("(no text on this page, it may be a picture)");
        }
        text.line();
        text.line();
    }
    text.cut |= lost;
    any.then(|| text.finish())
}

/// How many bytes the page description takes when unpacked, counted no further than `room`.
fn page_size(page: &page::Page, room: usize) -> usize {
    let size = |stream: &Stream| unpacked(stream).unwrap_or(usize::MAX);
    if let Some(stream) = page.raw().get::<Stream>("Contents") {
        return size(&stream);
    }
    let mut sum = 0usize;
    // The same stream can be in the list a million times.
    for stream in page.raw().get::<Array>("Contents").iter().flat_map(|a| a.filter_iter::<Stream>()) {
        sum = sum.saturating_add(size(&stream)).saturating_add(1);
        if sum > room {
            break;
        }
    }
    sum
}

/// Makes pictures and streams that unpack to too much unreadable, by breaking the `<<` that starts them. Says
/// whether that lost more than pictures, or `None` when it takes too long.
///
/// This looks at every `<<` and not only at the objects in the table of the file: a hostile file can have several
/// tables, and hayro searches the whole file when the table is wrong.
fn defuse(bytes: &mut [u8], end: Instant) -> Option<bool> {
    let (mut lost, mut total, mut at) = (false, 0usize, 0);
    while let Some(found) = find(&bytes[at..], b"<<") {
        let start = at + found;
        at = start + 1;
        // The rest was not checked, so hayro must not see it.
        if Instant::now() > end {
            return None;
        }
        let Some(stream) = Stream::from_bytes(&bytes[start..]) else { continue };
        let dict = stream.dict();
        let subtype = dict.get::<Name>("Subtype");
        let picture = subtype.as_ref().is_some_and(|s| s.as_ref() == b"Image");
        // Without the rest of the file, `None` can also mean that the value is in another object.
        let limit = if dict.contains_key("Subtype") { MAX_FORM } else { MAX_STREAM };
        let size = if picture || elsewhere(dict, "Filter") || elsewhere(dict, "F") {
            None
        } else {
            unpacked(&stream)
        };
        let keep = size.is_some_and(|s| s <= limit && total + s <= MAX_STREAMS);
        total += size.filter(|_| keep).unwrap_or(0);
        lost |= !keep && !picture;
        // A length in another object may differ from the one found here. Without it, hayro looks for the end of
        // the stream in the same way as here.
        let length = dict.get_raw::<Object>("Length");
        let mut hidden = false;
        if keep && matches!(length, Some(MaybeRef::Ref(_))) {
            let end = start + dict.data().len();
            let mut next = start;
            while let Some(i) = find(&bytes[next..end], b"/Length") {
                next += i + 1;
                bytes[next] = b'X';
            }
            // The name can be written in a way that is not found above.
            hidden = Dict::from_bytes(&bytes[start..]).is_none_or(|d| d.contains_key("Length"));
        }
        if !keep || hidden {
            bytes[start..start + 2].fill(b'x');
        }
    }
    Some(lost)
}

/// Whether the names of the filters are in another object, where a check of only this one cannot see them.
fn elsewhere(dict: &Dict, key: &str) -> bool {
    match dict.get_raw::<Object>(key) {
        Some(MaybeRef::Ref(_)) => true,
        Some(MaybeRef::NotRef(Object::Array(names))) => {
            names.raw_iter().any(|n| matches!(n, MaybeRef::Ref(_)))
        }
        _ => false,
    }
}

/// How many bytes the stream unpacks to at most, or `None` when it is a picture or could be very large.
fn unpacked(stream: &Stream) -> Option<usize> {
    let (data, filters) = (stream.raw_data(), stream.filters());
    if let [Filter::FlateDecode] = filters[..]
        && let Some(size) = inflated(&data)
    {
        return Some(size);
    }
    // The most that each filter can make out of one byte. This is also for data that is still encrypted.
    filters.iter().try_fold(data.len(), |size, filter| {
        size.checked_mul(match filter {
            Filter::FlateDecode => 1100,
            Filter::LzwDecode => 2600,
            Filter::RunLengthDecode => 64,
            Filter::Ascii85Decode => 4,
            Filter::AsciiHexDecode | Filter::Crypt => 1,
            _ => return None,
        })
    })
}

/// Counts what comes out, without keeping it. `None` when the data is damaged.
fn inflated(data: &[u8]) -> Option<usize> {
    // The same test as in hayro, which also takes data without this header.
    let header = data.len() > 1
        && data[0] & 15 == 8
        && data[1] & 32 == 0
        && (data[0] as u16 * 256 + data[1] as u16).is_multiple_of(31);
    let data = if header { &data[2..] } else { data };
    let (mut inflate, mut out) = (Decompress::new(false), vec![0; 1 << 16]);
    loop {
        let before = (inflate.total_in(), inflate.total_out());
        let status = inflate.decompress(&data[before.0 as usize..], &mut out, FlushDecompress::None).ok()?;
        let size = inflate.total_out() as usize;
        if status == Status::StreamEnd || size > MAX_STREAM {
            return Some(size);
        }
        if before == (inflate.total_in(), inflate.total_out()) {
            return None;
        }
    }
}

fn find(bytes: &[u8], word: &[u8]) -> Option<usize> {
    bytes.windows(word.len()).position(|w| w == word)
}

/// Where a letter ended.
struct Last {
    at: Point,
    /// The direction of the line, one long.
    along: Vec2,
    size: f64,
}

struct Letters<'t> {
    text: &'t mut Text,
    last: Option<Last>,
    /// The text and start of the last run of letters.
    run: Option<(String, Point)>,
    /// Whether there was a letter that is not blank.
    any: bool,
}

impl Letters<'_> {
    /// The only way out of a file that keeps hayro busy, such as forms in forms in forms.
    fn check(&mut self) {
        if self.text.stop() {
            // Unlike `panic!` this prints nothing.
            resume_unwind(Box::new("stop"));
        }
    }

    fn letter(&mut self, letter: &str, place: Affine, width: f64, vertical: bool) {
        let [a, b, c, d, x, y] = place.as_coeffs();
        let (across, up) = (Vec2::new(a, b), Vec2::new(c, d));
        let size = up.hypot() * 1000.0;
        let step = if vertical { -up * 1000.0 } else { across * width };
        let (at, long) = (Point::new(x, y), step.hypot());
        if !(size > 0.0 && size.is_finite() && x.is_finite() && y.is_finite()) {
            return self.text.push(letter);
        }
        let along = if long > 0.0 { step / long } else { Vec2::new(1.0, 0.0) };
        // A font without a list of its letters gives only these. One says as much as a line of them.
        let unknown = char::REPLACEMENT_CHARACTER;
        let again =
            letter.starts_with(unknown) && self.text.out.trim_end_matches([' ', '\t']).ends_with(unknown);
        if let Some(last) = &self.last {
            let gap = at - last.at;
            let (ahead, aside) = (gap.dot(last.along), gap.cross(last.along).abs());
            let size = size.max(last.size);
            // Raised and lowered numbers stay on their line.
            if aside > size * 0.5 || ahead < size * -3.0 || along.dot(last.along) < 0.9 {
                self.text.line();
            } else if again {
            } else if ahead > size * 1.5 {
                // The next cell of a table, or the next column.
                self.text.push("\t");
            } else if ahead > size * 0.15 && !letter.starts_with(' ') && !self.text.out.ends_with([' ', '\n'])
            {
                self.text.push(" ");
            }
        }
        if !again {
            self.text.push(letter);
        }
        let mut end = at + step;
        // A vowel sign that is drawn before its letter, as in Hindi, does not move the end of the word back.
        // In Arabic and Hebrew every letter does.
        let leftward = letter.chars().any(|c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fefc}'));
        if let Some(last) = &self.last
            && !leftward
            && !self.text.out.ends_with('\n')
            && (-size..0.0).contains(&(end - last.at).dot(along))
        {
            end = last.at;
        }
        self.last = Some(Last { at: end, along, size });
    }
}

/// The text of one letter. Search would not find "office" when `ffi` is one sign, as in many PDF files.
fn plain(letter: Option<BfString>) -> String {
    let text = match letter {
        Some(BfString::Char(c)) => c.to_string(),
        Some(BfString::String(s)) => s,
        None => return char::REPLACEMENT_CHARACTER.into(),
    };
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\u{fb00}' => out += "ff",
            '\u{fb01}' => out += "fi",
            '\u{fb02}' => out += "fl",
            '\u{fb03}' => out += "ffi",
            '\u{fb04}' => out += "ffl",
            '\u{ad}' => {}
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

impl<'a> Device<'a> for Letters<'_> {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        self.check();
        let mut letters = Vec::new();
        for glyph in run.glyphs() {
            let width = match &**glyph {
                Glyph::Outline(g) => g.advance_width(),
                Glyph::Type3(g) => g.advance_width(),
            };
            letters.push((
                plain(glyph.as_unicode()),
                props.transform * glyph.transform(),
                width.unwrap_or(500.0),
            ));
        }
        let Some((_, first, _)) = letters.first() else { return };
        let start = *first * Point::ZERO;
        let whole: String = letters.iter().map(|l| l.0.as_str()).collect();
        // Bold and outlined text is often the same text drawn twice.
        if let Some((text, at)) = &self.run
            && *text == whole
            && at.distance(start) < 1.0
        {
            return;
        }
        self.any |= whole.chars().any(|c| !c.is_whitespace() && c != char::REPLACEMENT_CHARACTER);
        self.run = Some((whole, start));
        let vertical = run.writing_mode() == WritingMode::Vertical;
        for (letter, place, width) in letters {
            self.letter(&letter, place, width as f64, vertical);
        }
    }

    fn push_clip_path(&mut self, _: &ClipPath) {
        self.check();
    }

    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {
        self.check();
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {
        self.check();
    }

    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {
        self.check();
    }

    fn pop_clip(&mut self) {}

    fn pop_transparency_group(&mut self) {}
}

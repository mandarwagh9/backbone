//! Text from PDF, Word, Excel, PowerPoint and OpenDocument text files.
//!
//! These files come from anywhere and can be damaged or made to do harm. So every document is read on its
//! own thread with a time limit, everything that unpacks counts the real bytes, and nothing goes to disk.

mod office;
mod pdf;

use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// Documents hold pictures, so they are much larger than their text. The whole file is in memory while it is
/// read, which is what sets this limit. Files above it are mostly scans.
pub const MAX_BYTES: u64 = 50_000_000;
/// The same limit as for a plain text file.
const MAX_TEXT: usize = 2_000_000;
/// A document that takes longer is cut off here.
const SLOW: Duration = Duration::from_secs(10);
/// After this the thread is given up, in case a library never comes back.
const STUCK: Duration = Duration::from_secs(20);

/// Whether a file that starts like this can be a document.
pub fn is_document(start: &[u8]) -> bool {
    start.starts_with(b"%PDF") || start.starts_with(b"PK\x03\x04")
}

/// `None` when there is no text: the file is damaged, needs a password, holds only pictures or is something
/// else, such as a zip file with photos.
pub fn text(bytes: Vec<u8>) -> Option<String> {
    let (send, receive) = mpsc::channel();
    // Room for the deepest nesting that the PDF library allows. Only what is used takes memory.
    let thread = thread::Builder::new().name("document".into()).stack_size(64 << 20);
    // A panic ends only this thread. Then nothing is sent, and the file counts as unreadable.
    let run =
        move || send.send(if bytes.starts_with(b"%PDF") { pdf::text(bytes) } else { office::text(bytes) });
    thread.spawn(run).ok()?;
    receive.recv_timeout(STUCK).ok()?
}

/// The text so far, and whether some of the document is missing from it.
struct Text {
    out: String,
    cut: bool,
    end: Instant,
}

impl Text {
    fn new() -> Text {
        Text { out: String::new(), cut: false, end: Instant::now() + SLOW }
    }

    /// Whether to read no further, because there is enough text or it takes too long.
    fn stop(&mut self) -> bool {
        self.cut |= Instant::now() > self.end;
        self.cut
    }

    fn push(&mut self, text: &str) {
        if self.out.len() + text.len() > MAX_TEXT {
            self.cut = true;
        }
        if !self.cut {
            self.out += text;
        }
    }

    /// Ends the line. Leaves at most one empty line.
    fn line(&mut self) {
        let end = self.out.trim_end_matches([' ', '\t']).len();
        self.out.truncate(end);
        if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            self.push("\n");
        }
    }

    fn finish(self) -> String {
        let text = self.out.trim_end();
        match self.cut {
            true => format!("{text}\n(some of this document could not be read)"),
            false => text.into(),
        }
    }
}

#[cfg(test)]
pub mod tests;

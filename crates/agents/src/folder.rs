//! The only things an agent can do: list, search and read files with text in one folder.

use crate::documents;
use std::{
    borrow::Cow,
    fs::{self, File as Disk},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

/// More files than this make every search slow, and a small model cannot use them.
const MAX_FILES: usize = 2000;
const MAX_FILE_BYTES: u64 = 2_000_000;
/// Folders in folders. Nobody's own files are this deep, and a hostile archive could unpack to thousands.
const MAX_DEPTH: usize = 64;
/// For the text of all documents together. Above it, a document is taken apart again for each search.
const MAX_KEPT: usize = 64_000_000;

struct File {
    /// Relative to the folder, with `/`.
    name: String,
    path: PathBuf,
    bytes: u64,
    /// The text of a document such as a PDF. A search reads every file, and taking them apart is slow.
    document: OnceLock<Option<String>>,
}

pub struct Folder {
    /// With every link followed. `None` on the rare drive that cannot tell.
    root: Option<PathBuf>,
    files: Vec<File>,
    /// How much text is kept in `document` of all files.
    kept: AtomicUsize,
    /// Folders inside that could not be opened. They count as unreadable files.
    closed: usize,
    /// There are more files than the agent gets to see.
    pub incomplete: bool,
    /// Whether nobody waits for the answer any more.
    stop: Box<dyn Fn() -> bool + Send + Sync>,
}

pub struct Found {
    pub text: String,
    /// The files with matching lines, best first.
    pub files: Vec<String>,
    /// How many files could not be searched, because they have no text, are damaged or are too large.
    pub unreadable: usize,
}

pub struct All {
    pub text: String,
    pub files: usize,
    pub unreadable: usize,
}

impl Folder {
    pub fn open(root: &Path) -> Result<Folder, String> {
        if !root.is_dir() {
            return Err(format!("there is no folder {}", root.display()));
        }
        // On Windows this is also the spelling in which a file named `con` or `a.` is that file, and not
        // the console or `a`.
        let whole = fs::canonicalize(root).ok();
        let mut folder = Folder {
            root: whole.clone(),
            files: Vec::new(),
            kept: AtomicUsize::new(0),
            closed: 0,
            incomplete: false,
            stop: Box::new(|| false),
        };
        folder
            .add(whole.as_deref().unwrap_or(root), "", MAX_DEPTH)
            .map_err(|e| format!("{}: {e}", root.display()))?;
        Ok(folder)
    }

    /// Reads no further file once `stop` is true. What was found until then is of no use.
    pub fn with_stop(self, stop: impl Fn() -> bool + Send + Sync + 'static) -> Folder {
        Folder { stop: Box::new(stop), ..self }
    }

    fn add(&mut self, dir: &Path, prefix: &str, deeper: usize) -> io::Result<()> {
        let mut entries: Vec<_> = fs::read_dir(dir)?.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(kind) = visible(&entry) else { continue };
            let full = format!("{prefix}{name}");
            if kind.is_dir() {
                let closed = deeper == 0 || self.add(&entry.path(), &format!("{full}/"), deeper - 1).is_err();
                self.closed += closed as usize;
            } else if self.files.len() == MAX_FILES {
                self.incomplete = true;
            } else if kind.is_file() {
                let bytes = entry.metadata().map_or(0, |m| m.len());
                self.files.push(File { name: full, path: entry.path(), bytes, document: OnceLock::new() });
            }
            if self.incomplete {
                break;
            }
        }
        Ok(())
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|f| f.name.as_str())
    }

    pub fn list(&self, limit: usize) -> String {
        let lines: Vec<_> = self.files.iter().map(|f| format!("{} ({} bytes)", f.name, f.bytes)).collect();
        cut(&lines.join("\n"), limit)
    }

    /// Every file with its text, or `None` when that is longer than `limit`.
    pub fn all(&self, limit: usize) -> Option<All> {
        // Without this, a large folder would be read only to find that out.
        if self.incomplete || self.files.len() > 200 {
            return None;
        }
        let mut all = All { text: String::new(), files: 0, unreadable: self.closed };
        if self.closed > 0 {
            all.text += &format!("Folders that could not be opened: {}\n\n", self.closed);
        }
        for file in self.files.iter().take_while(|_| !(self.stop)()) {
            match self.text(file) {
                Some(text) => {
                    all.text += &format!("File {}:\n{}\n\n", file.name, text.trim_end());
                    all.files += 1;
                }
                None => {
                    all.text += &format!("File {} is not text and could not be read.\n\n", file.name);
                    all.unreadable += 1;
                }
            }
            if size(&all.text) > limit {
                return None;
            }
        }
        Some(all)
    }

    /// The lines that hold any of the words. Those with the most of them come first.
    pub fn search(&self, words: &str, limit: usize) -> Found {
        let lower = words.to_lowercase();
        let mut wanted: Vec<&str> = lower.split_whitespace().collect();
        wanted.sort_unstable();
        wanted.dedup();
        let (mut lines, mut unreadable) = (Vec::new(), self.closed);
        for file in self.files.iter().take_while(|_| !(self.stop)()) {
            let Some(text) = self.text(file) else {
                unreadable += 1;
                continue;
            };
            for (number, line) in text.lines().enumerate() {
                let lower = line.to_lowercase();
                let hits = wanted.iter().filter(|w| lower.contains(**w)).count();
                if hits > 0 {
                    let line: String = line.trim().chars().take(200).collect();
                    lines.push((hits, &file.name, format!("{}, line {}: {line}", file.name, number + 1)));
                }
            }
        }
        // Keeps the order of lines with equally many words.
        lines.sort_by_key(|(hits, ..)| std::cmp::Reverse(*hits));
        let mut files: Vec<String> = Vec::new();
        for (_, name, _) in &lines {
            if !files.contains(name) {
                files.push((*name).clone());
            }
        }
        let text = match lines.is_empty() {
            true => format!("No line contains {words:?}. Try another word."),
            false => cut(&lines.into_iter().map(|l| l.2).collect::<Vec<_>>().join("\n"), limit),
        };
        Found { text, files, unreadable }
    }

    /// Part of a file, from a line on. Only names from the list work, so nothing else can be read.
    pub fn read(&self, name: &str, start_line: u64, limit: usize) -> String {
        let Some(file) = self.files.iter().find(|f| f.name == name) else {
            return format!("There is no file {name:?} in the folder.");
        };
        let Some(text) = self.text(file) else {
            return format!(
                "{name} could not be read. It has no text, needs a password, is damaged or is too large."
            );
        };
        let (mut out, mut used) = (String::new(), 0);
        let skip = start_line.max(1) as usize - 1;
        for (number, line) in text.lines().enumerate().skip(skip) {
            used += size(line) + 1;
            if !out.is_empty() && used > limit {
                return format!("{out}(more: read again with start_line {})", number + 1);
            }
            out += &cut(line, limit);
            out.push('\n');
        }
        if out.is_empty() { "(nothing here)".into() } else { out }
    }

    /// `None` when the file has no text, is too large or cannot be read.
    fn text<'a>(&self, file: &'a File) -> Option<Cow<'a, str>> {
        if let Some(text) = file.document.get() {
            return text.as_deref().map(Cow::Borrowed);
        }
        // A folder on the way can have become a link since the files were listed.
        if let Some(root) = &self.root
            && !fs::canonicalize(&file.path).ok()?.starts_with(root)
        {
            return None;
        }
        let mut disk = Disk::open(&file.path).ok()?;
        let mut bytes = Vec::new();
        disk.by_ref().take(8).read_to_end(&mut bytes).ok()?;
        let document = documents::is_document(&bytes);
        let limit = if document { documents::MAX_BYTES } else { MAX_FILE_BYTES };
        if file.bytes > limit {
            return None;
        }
        // The file can have grown since it was listed.
        disk.take(limit).read_to_end(&mut bytes).ok()?;
        if !document {
            return plain(&bytes).map(Cow::Owned);
        }
        let text = documents::text(bytes);
        let size = text.as_ref().map_or(0, String::len);
        if self.kept.fetch_add(size, Ordering::Relaxed) + size > MAX_KEPT {
            self.kept.fetch_sub(size, Ordering::Relaxed);
            return text.map(Cow::Owned);
        }
        file.document.get_or_init(|| text).as_deref().map(Cow::Borrowed)
    }
}

/// `None` when the bytes are not text.
fn plain(bytes: &[u8]) -> Option<String> {
    if let [0xff, 0xfe, rest @ ..] = bytes {
        // Windows PowerShell 5 and older versions of Notepad write this.
        let units = rest.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        return Some(char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect());
    }
    if bytes.contains(&0) {
        return None;
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    Some(String::from_utf8_lossy(bytes).into_owned())
}

/// How much of the model's memory a text takes, in halves of a token. Two bytes for each token is on
/// the safe side for words, but many models have a token for every single digit and sign.
pub fn size(text: &str) -> usize {
    text.bytes().map(weight).sum()
}

fn weight(byte: u8) -> usize {
    if byte.is_ascii_digit() || byte.is_ascii_punctuation() { 2 } else { 1 }
}

/// The start of a text, with at most this [`size`].
pub fn start(text: &str, limit: usize) -> &str {
    let mut used = 0;
    let end = text.bytes().position(|b| {
        used += weight(b);
        used > limit
    });
    let end = end.unwrap_or(text.len());
    // Without splitting a character.
    &text[..(0..=end).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0)]
}

fn cut(text: &str, limit: usize) -> String {
    let start = start(text, limit);
    if start.len() == text.len() { text.into() } else { format!("{start}\n(cut off here)") }
}

/// What kind of entry this is, when an agent may see it. Hidden files often hold passwords and program
/// data. A link could lead out of the folder.
pub fn visible(entry: &fs::DirEntry) -> Option<fs::FileType> {
    let kind = entry.file_type().ok()?;
    let dot = entry.file_name().as_encoded_bytes().starts_with(b".");
    (!dot && !kind.is_symlink() && !hidden(entry)).then_some(kind)
}

/// Windows marks hidden files and folders with an attribute, such as `AppData`.
#[cfg(windows)]
fn hidden(entry: &fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
    // What cannot be checked is left out.
    entry.metadata().map_or(true, |m| m.file_attributes() & HIDDEN_OR_SYSTEM != 0)
}

#[cfg(not(windows))]
fn hidden(_: &fs::DirEntry) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Temp {
            let dir = std::env::temp_dir().join(format!("backbone-agents-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("in/sub")).unwrap();
            Temp(dir)
        }

        fn write(&self, name: &str, data: impl AsRef<[u8]>) {
            fs::write(self.0.join(name), data).unwrap();
        }

        fn open(&self) -> Folder {
            Folder::open(&self.0.join("in")).unwrap()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn nothing_outside_the_folder_or_hidden_can_be_read() {
        let t = Temp::new("outside");
        t.write("secret.txt", "secret");
        t.write("in/a.txt", "open");
        t.write("in/.env", "secret");
        fs::create_dir(t.0.join("in/.git")).unwrap();
        t.write("in/.git/config", "secret");
        #[cfg(unix)]
        std::os::unix::fs::symlink(t.0.join("secret.txt"), t.0.join("in/link.txt")).unwrap();
        let f = t.open();
        assert_eq!(f.names().collect::<Vec<_>>(), ["a.txt"]);
        let absolute = t.0.join("secret.txt").display().to_string();
        for name in ["../secret.txt", "sub/../../secret.txt", ".env", ".git/config", "link.txt", &absolute] {
            assert!(f.read(name, 1, 8000).starts_with("There is no file"), "{name}");
        }
        assert!(f.search("secret", 8000).files.is_empty());
        assert!(Folder::open(&t.0.join("nowhere")).is_err());
    }

    #[test]
    fn search_puts_the_best_lines_first_and_counts_what_it_cannot_read() {
        let t = Temp::new("search");
        t.write("in/a.txt", "The wifi is slow\nnothing");
        t.write("in/sub/b.md", "Guest WIFI password: spoon");
        t.write("in/c.bin", [0, 1, 2]);
        t.write("in/d.pdf", "%PDF-1.7 wifi");
        let wide: Vec<u8> = "wifi in wide text".encode_utf16().flat_map(u16::to_le_bytes).collect();
        t.write("in/e.txt", [&[0xff, 0xfe], &wide[..]].concat());
        let r = t.open().search("Wifi password wifi", 8000);
        assert_eq!(r.files, ["sub/b.md", "a.txt", "e.txt"]);
        assert!(r.text.starts_with("sub/b.md, line 1: Guest WIFI"), "{}", r.text);
        assert_eq!(r.unreadable, 2);
        assert!(t.open().search("zebra", 8000).text.starts_with("No line contains"));
    }

    #[test]
    fn a_search_that_nobody_waits_for_ends_after_the_current_file() {
        let t = Temp::new("stop");
        for i in 0..9 {
            t.write(&format!("in/{i}.txt"), "wifi");
        }
        let asked = AtomicUsize::new(0);
        let f = t.open().with_stop(move || asked.fetch_add(1, Ordering::Relaxed) == 3);
        assert_eq!(f.search("wifi", 8000).files, ["0.txt", "1.txt", "2.txt"]);
        assert_eq!(f.search("wifi", 8000).files.len(), 9);
    }

    #[test]
    fn documents_are_searched_and_their_text_is_kept() {
        let t = Temp::new("documents");
        t.write("in/a.docx", documents::tests::docx("<w:p><w:r><w:t>The rent is 900</w:t></w:r></w:p>"));
        t.write("in/b.docx", "PK\x03\x04 broken");
        let f = t.open();
        for _ in 0..2 {
            let r = f.search("rent", 8000);
            assert_eq!((r.text.as_str(), r.unreadable), ("a.docx, line 1: The rent is 900", 1));
            // The second time, the text can only come from memory.
            let _ = fs::remove_file(t.0.join("in/a.docx"));
        }
        assert_eq!(f.all(8000).unwrap().files, 1);
        assert!(f.read("b.docx", 1, 8000).contains("could not be read"));
    }

    #[test]
    fn long_files_are_read_in_parts_without_losing_a_line() {
        let t = Temp::new("long");
        let lines: Vec<String> = (1..=300).map(|i| format!("line {i} {}", "\u{e9}".repeat(40))).collect();
        t.write("in/long.txt", lines.join("\n"));
        t.write("in/one.txt", "\u{e9}".repeat(5000));
        let f = t.open();
        let (mut start, mut seen) = (1, Vec::new());
        loop {
            let part = f.read("long.txt", start, 1000);
            assert!(part.len() < 1100);
            seen.extend(part.lines().filter(|l| l.starts_with("line")).map(String::from));
            let Some((_, next)) = part.split_once("start_line ") else { break };
            start = next.trim_end_matches(')').parse().unwrap();
        }
        assert_eq!(seen, lines);
        assert!(f.read("one.txt", 1, 1001).contains("cut off"));
        assert_eq!(f.read("long.txt", 9999, 1000), "(nothing here)");
        assert_eq!(f.read("long.txt", 0, 1000), f.read("long.txt", 1, 1000));
    }
}

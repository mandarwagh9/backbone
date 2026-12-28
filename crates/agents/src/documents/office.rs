//! Word, Excel, PowerPoint and OpenDocument text files are zip files with XML inside.

use super::Text;
use quick_xml::{
    Reader, XmlVersion,
    escape::resolve_predefined_entity,
    events::{BytesStart, Event},
};
use std::io::{Cursor, Read};
use zip::ZipArchive;

/// For all parts of one document together, counted while they are unpacked.
const MAX_UNPACKED: u64 = 64 << 20;
/// Files made by Word have a few hundred at most, or thousands with many pictures.
const MAX_PARTS: usize = 10_000;
/// Deeper than tables in tables in text boxes ever go.
const MAX_DEPTH: usize = 256;

pub fn text(bytes: Vec<u8>) -> Option<String> {
    // The zip crate keeps a record for every entry, and a small file can list a million.
    if bytes.windows(4).filter(|w| w == b"PK\x01\x02").count() > MAX_PARTS {
        return None;
    }
    let mut package =
        Package { zip: ZipArchive::new(Cursor::new(bytes)).ok()?, room: MAX_UNPACKED, cut: false };
    let mut text = Text::new();
    if let Some(main) = package.links("").into_iter().find(|l| l.kind == "officeDocument") {
        let xml = package.part(&main.target)?;
        match root(&xml)?.as_str() {
            "document" => word(&mut package, &main.target, &xml, &mut text),
            "workbook" => excel(&mut package, &main.target, &xml, &mut text),
            "presentation" => slides(&mut package, &main.target, &xml, &mut text),
            _ => return None,
        }
    } else if package.part("mimetype")?.starts_with("application/vnd.oasis.opendocument.text") {
        flow(&package.part("content.xml")?, true, &mut text);
    } else {
        return None;
    }
    text.cut |= package.cut;
    // An empty document is empty, but one that broke off before the first word is unreadable.
    (!text.cut || !text.out.trim().is_empty()).then(|| text.finish())
}

struct Package {
    zip: ZipArchive<Cursor<Vec<u8>>>,
    room: u64,
    /// A part was damaged or too large.
    cut: bool,
}

/// How one part names another, such as a presentation its slides.
struct Link {
    id: String,
    /// The last word of the type, such as `slide`. What comes before it differs between versions.
    kind: String,
    target: String,
}

impl Package {
    /// As much of a part as could be read. The size in the zip file can be a lie, so only real bytes count.
    fn part(&mut self, name: &str) -> Option<String> {
        let mut bytes = Vec::new();
        let read = self.zip.by_name(name).ok()?.take(self.room).read_to_end(&mut bytes);
        self.room -= bytes.len() as u64;
        self.cut |= read.is_err() || self.room == 0;
        Some(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').into())
    }

    fn links(&mut self, part: &str) -> Vec<Link> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let xml = self.part(format!("{dir}/_rels/{file}.rels").trim_start_matches('/')).unwrap_or_default();
        let mut links = Vec::new();
        walk(&xml, |node| {
            if let Node::Open("Relationship", tag) = node {
                let get = |name| attribute(tag, name).unwrap_or_default();
                let kind = get("Type").rsplit('/').next().unwrap_or_default().into();
                links.push(Link { id: get("Id"), kind, target: resolve(dir, &get("Target")) });
            }
            true
        });
        links
    }
}

/// `../a.xml` as seen from the folder `dir`.
fn resolve(dir: &str, target: &str) -> String {
    if let Some(whole) = target.strip_prefix('/') {
        return whole.into();
    }
    let mut path: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for step in target.split('/') {
        match step {
            ".." => drop(path.pop()),
            "." => {}
            _ => path.push(step),
        }
    }
    path.join("/")
}

enum Node<'a> {
    /// The names are without the part before the colon, which each program can choose.
    Open(&'a str, &'a BytesStart<'a>),
    Close(&'a str),
    Text(&'a str),
}

/// Calls `see` for each part of the XML until it returns false. Says whether the XML was whole.
///
/// Entities that the file defines itself are left out, so they cannot grow and nothing else is opened.
fn walk(xml: &str, mut see: impl FnMut(Node) -> bool) -> bool {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().expand_empty_elements = true;
    let mut depth = 0;
    loop {
        let go = match reader.read_event() {
            Ok(Event::Start(tag)) => {
                depth += 1;
                depth <= MAX_DEPTH && see(Node::Open(tag.local_name().as_ref(), &tag))
            }
            Ok(Event::End(tag)) => {
                depth -= 1;
                see(Node::Close(tag.local_name().as_ref()))
            }
            Ok(Event::Text(text)) => see(Node::Text(&text)),
            Ok(Event::CData(text)) => see(Node::Text(&text)),
            Ok(Event::GeneralRef(name)) => match name.resolve_char_ref() {
                Ok(Some(c)) => see(Node::Text(c.encode_utf8(&mut [0; 4]))),
                _ => see(Node::Text(resolve_predefined_entity(&name).unwrap_or_default())),
            },
            Ok(Event::Eof) => return depth == 0,
            Ok(_) => true,
            Err(_) => false,
        };
        if !go {
            return false;
        }
    }
}

fn attribute(tag: &BytesStart, name: &str) -> Option<String> {
    let found = tag.attributes().flatten().find(|a| a.key.local_name().as_ref() == name)?;
    Some(found.normalized_value(XmlVersion::default()).ok()?.into_owned())
}

/// The `r:id` that names another part. A slide also has an `id` without a prefix.
fn link_id(tag: &BytesStart) -> Option<String> {
    let mut all = tag.attributes().flatten();
    all.find(|a| a.key.prefix().is_some() && a.key.local_name().as_ref() == "id").map(|a| a.value.to_string())
}

fn root(xml: &str) -> Option<String> {
    let mut name = None;
    walk(xml, |node| {
        if let Node::Open(n, _) = node {
            name = Some(n.to_string());
        }
        name.is_none()
    });
    name
}

fn word(package: &mut Package, main: &str, xml: &str, text: &mut Text) {
    flow(xml, false, text);
    let mut seen = Vec::new();
    for link in package.links(main) {
        if !["footnotes", "endnotes", "comments", "header", "footer"].contains(&link.kind.as_str()) {
            continue;
        }
        let mut more = Text { end: text.end, ..Text::new() };
        flow(&package.part(&link.target).unwrap_or_default(), false, &mut more);
        let found = more.out.trim();
        // The first, the even and the other pages can each have the same header.
        if !found.is_empty() && !seen.iter().any(|s| s == found) {
            text.line();
            text.push(&format!("[{}]\n{found}\n", link.kind));
            seen.push(found.to_string());
        }
        text.cut |= more.cut;
    }
}

fn slides(package: &mut Package, main: &str, xml: &str, text: &mut Text) {
    let links = package.links(main);
    let mut order = Vec::new();
    text.cut |= !walk(xml, |node| {
        if let Node::Open("sldId", tag) = node {
            order.extend(link_id(tag));
        }
        true
    });
    for (number, id) in order.iter().enumerate() {
        if text.stop() {
            return;
        }
        let Some(slide) = links.iter().find(|l| l.id == *id) else { continue };
        text.line();
        text.push(&format!("[slide {}]\n", number + 1));
        flow(&package.part(&slide.target).unwrap_or_default(), false, text);
        if let Some(notes) = package.links(&slide.target).iter().find(|l| l.kind == "notesSlide") {
            text.line();
            text.push("[notes]\n");
            flow(&package.part(&notes.target).unwrap_or_default(), false, text);
        }
    }
}

/// Running text with tables: a paragraph or table row is a line, and there is a tab between cells.
fn flow(xml: &str, odt: bool, text: &mut Text) {
    // How deep the reader is in cells, in text and in something to leave out.
    let (mut cells, mut words, mut skip) = (0u32, 0u32, 0u32);
    let whole = walk(xml, |node| {
        match node {
            // Settings, slide numbers, the old place of moved text, deleted text, and the copy of a text box
            // for old programs.
            Node::Open("pPr" | "fld" | "moveFrom" | "tracked-changes" | "Fallback", _) => skip += 1,
            Node::Close("pPr" | "fld" | "moveFrom" | "tracked-changes" | "Fallback") => skip -= 1,
            _ if skip > 0 => {}
            Node::Open("t", _) if !odt => words += 1,
            Node::Close("t") if !odt => words -= 1,
            Node::Open("p" | "h", _) if odt => words += 1,
            Node::Open("tc" | "table-cell", _) => cells += 1,
            Node::Open("tab", _) => text.push("\t"),
            Node::Open("noBreakHyphen", _) => text.push("-"),
            Node::Open("s", tag) if odt => {
                let count = attribute(tag, "c").and_then(|c| c.parse().ok()).unwrap_or(1);
                text.push(&" ".repeat(count.min(100)));
            }
            Node::Open("br" | "cr" | "line-break", _) => between(cells, text),
            Node::Close("p" | "h") => {
                words -= odt as u32;
                between(cells, text);
            }
            Node::Close("tc" | "table-cell") => {
                cells -= 1;
                let end = text.out.trim_end_matches(' ').len();
                text.out.truncate(end);
                text.push("\t");
            }
            Node::Close("tr" | "table-row") => between(cells, text),
            Node::Text(t) if words > 0 => text.push(t),
            _ => {}
        }
        !text.stop()
    });
    text.cut |= !whole;
}

/// A cell stays on the line of its row.
fn between(cells: u32, text: &mut Text) {
    if cells == 0 { text.line() } else { text.push(" ") }
}

fn excel(package: &mut Package, main: &str, xml: &str, text: &mut Text) {
    let links = package.links(main);
    let (mut sheets, mut from_1904) = (Vec::new(), false);
    text.cut |= !walk(xml, |node| {
        match node {
            Node::Open("sheet", tag) => {
                sheets.push((attribute(tag, "name").unwrap_or_default(), link_id(tag)));
            }
            Node::Open("workbookPr", tag) => {
                from_1904 = attribute(tag, "date1904").is_some_and(|v| v == "1" || v == "true");
            }
            _ => {}
        }
        true
    });
    let mut part = |kind| {
        let link = links.iter().find(|l| l.kind == kind);
        link.and_then(|l| package.part(&l.target)).unwrap_or_default()
    };
    let (strings, dates) = (strings(&part("sharedStrings")), dates(&part("styles")));
    for (name, id) in sheets {
        let Some(link) = links.iter().find(|l| Some(&l.id) == id.as_ref()) else { continue };
        if text.stop() {
            return;
        }
        text.line();
        text.push(&format!("[sheet {name}]\n"));
        let xml = package.part(&link.target).unwrap_or_default();
        sheet(&xml, &strings, &dates, from_1904, text);
    }
}

fn sheet(xml: &str, strings: &[String], dates: &[bool], from_1904: bool, text: &mut Text) {
    let (mut kind, mut style, mut value, mut inside) = (String::new(), 0, String::new(), false);
    let (mut column, mut filled) = (0usize, 0usize);
    let whole = walk(xml, |node| {
        match node {
            Node::Open("row", _) => (column, filled) = (0, 0),
            Node::Open("c", tag) => {
                column = attribute(tag, "r").map_or(column + 1, |r| number(&r));
                kind = attribute(tag, "t").unwrap_or_default();
                style = attribute(tag, "s").and_then(|s| s.parse().ok()).unwrap_or(0);
                value.clear();
            }
            // `t` holds text that is in the cell itself.
            Node::Open("v" | "t", _) => inside = true,
            Node::Close("v" | "t") => inside = false,
            Node::Text(t) if inside => value += t,
            Node::Close("c") => {
                let shown = match kind.as_str() {
                    "s" => value
                        .trim()
                        .parse()
                        .ok()
                        .and_then(|i: usize| strings.get(i))
                        .cloned()
                        .unwrap_or_default(),
                    "b" => if value == "1" { "TRUE" } else { "FALSE" }.into(),
                    "" | "n" => match value.trim().parse::<f64>() {
                        Ok(n) if dates.get(style) == Some(&true) => {
                            date(n, from_1904).unwrap_or(value.clone())
                        }
                        // Excel writes 0.1 as 0.10000000000000001.
                        Ok(n) if n.abs() < 1e15 => n.to_string(),
                        _ => value.clone(),
                    },
                    _ => value.clone(),
                };
                if !shown.trim().is_empty() {
                    // Empty cells keep the columns in line. A far one does not need thousands of them.
                    text.push(&"\t".repeat(column.saturating_sub(filled.max(1)).min(20)));
                    text.push(&shown.replace(['\r', '\n'], " "));
                    filled = column;
                }
            }
            Node::Close("row") if filled > 0 => text.line(),
            _ => {}
        }
        !text.stop()
    });
    text.cut |= !whole;
}

/// The column in a name such as `AB12`, from 1.
fn number(cell: &str) -> usize {
    let letters = cell.bytes().take(3).take_while(u8::is_ascii_uppercase);
    letters.fold(0, |n, b| n * 26 + (b - b'A') as usize + 1)
}

fn strings(xml: &str) -> Vec<String> {
    let (mut all, mut inside, mut sound) = (Vec::new(), false, false);
    walk(xml, |node| {
        match node {
            Node::Open("si", _) => all.push(String::new()),
            Node::Open("t", _) => inside = !sound,
            Node::Close("t") => inside = false,
            // How a Japanese name is said, which is not part of the text.
            Node::Open("rPh", _) => sound = true,
            Node::Close("rPh") => sound = false,
            Node::Text(t) if inside => all.last_mut().into_iter().for_each(|s| *s += t),
            _ => {}
        }
        true
    });
    // Else a million cells could each hold a long text of only spaces, which never fills the limit for text.
    all.into_iter().map(|s| s.trim().to_string()).collect()
}

/// For each style of a cell, whether it shows a number as a date or time.
fn dates(xml: &str) -> Vec<bool> {
    let (mut own, mut styles, mut inside) = (Vec::new(), Vec::new(), false);
    walk(xml, |node| {
        match node {
            Node::Open("numFmt", tag) => {
                let code = attribute(tag, "formatCode").unwrap_or_default();
                // Texts such as "days" and colours such as [Red] are not part of the format.
                let mut quiet = false;
                let mut letters = code.chars().filter(|c| {
                    match c {
                        '"' => quiet = !quiet,
                        '[' => quiet = true,
                        ']' => quiet = false,
                        _ => {}
                    }
                    !quiet
                });
                if letters.any(|c| "ymdhYMDH".contains(c)) {
                    own.push(attribute(tag, "numFmtId").unwrap_or_default());
                }
            }
            Node::Open("cellXfs", _) => inside = true,
            Node::Close("cellXfs") => inside = false,
            Node::Open("xf", tag) if inside => {
                let id = attribute(tag, "numFmtId").unwrap_or_default();
                // The dates and times that every Excel knows.
                styles.push(matches!(id.parse(), Ok(14..=22 | 45..=47)) || own.contains(&id));
            }
            _ => {}
        }
        true
    });
    styles
}

/// A date or time that is stored as the number of days since the end of 1899, or since the start of 1904.
fn date(days: f64, from_1904: bool) -> Option<String> {
    let minutes = (days * 1440.0).round();
    if (0.0..1440.0).contains(&minutes) {
        return Some(format!("{:02}:{:02}", minutes as i64 / 60, minutes as i64 % 60));
    }
    // From March 1900 on, since Excel has a 29 February in that year. Until the end of 9999.
    if !(61.0 * 1440.0..2_958_466.0 * 1440.0).contains(&minutes) {
        return None;
    }
    let (day, minute) = (minutes as i64 / 1440, minutes as i64 % 1440);
    // From a count of days to a date, after Howard Hinnant's `civil_from_days`.
    let z = day + if from_1904 { 1462 } else { 0 } - 25569 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let date = format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + (m <= 2) as i64);
    Some(if minute == 0 { date } else { format!("{date} {:02}:{:02}", minute / 60, minute % 60) })
}

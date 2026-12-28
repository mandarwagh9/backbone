//! The sample files are made here, so it is plain what is in them.

use super::*;
use flate2::{Compress, Compression, FlushCompress};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

fn pack(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn links(all: &[(&str, &str, &str)]) -> String {
    let one = |(id, kind, target): &(&str, &str, &str)| {
        format!(r#"<Relationship Id="{id}" Type="http://a/relationships/{kind}" Target="{target}"/>"#)
    };
    format!("<Relationships>{}</Relationships>", all.iter().map(one).collect::<String>())
}

fn main_part(target: &str) -> String {
    links(&[("rId1", "officeDocument", target)])
}

pub fn docx(body: &str) -> Vec<u8> {
    let xml = format!("<?xml version=\"1.0\"?><w:document><w:body>{body}</w:body></w:document>");
    pack(&[("_rels/.rels", &main_part("word/document.xml")), ("word/document.xml", &xml)])
}

#[test]
fn word_keeps_paragraphs_tables_and_notes() {
    let cell = |t: &str| format!("<w:tc><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:tc>");
    let body = format!(
        "<w:p><w:pPr><w:tabs><w:tab w:val=\"left\"/></w:tabs></w:pPr><w:r><w:t>Caf\u{e9} </w:t></w:r><w:r><w:t>&amp; \
         na\u{ef}ve &#8364;5</w:t></w:r></w:p>\
         <w:p><w:r><w:t>\u{915}\u{93f}\u{930}\u{93e}\u{92f}\u{93e}</w:t><w:tab/><w:t>next</w:t><w:br/><w:t>line</w:t>\
         <w:delText>gone</w:delText></w:r></w:p>\
         <w:tbl><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>",
        cell("Item"),
        cell("Price"),
        cell("Tea"),
        cell("40")
    );
    let xml = format!("<w:document><w:body>{body}</w:body></w:document>");
    let header = "<w:hdr><w:p><w:r><w:t>Header</w:t></w:r></w:p></w:hdr>";
    let file = pack(&[
        ("_rels/.rels", &main_part("/word/document.xml")),
        ("word/document.xml", &xml),
        ("word/_rels/document.xml.rels", &links(&[("a", "header", "h1.xml"), ("b", "header", "h2.xml")])),
        ("word/h1.xml", header),
        ("word/h2.xml", header),
    ]);
    assert_eq!(
        text(file).unwrap(),
        "Caf\u{e9} & na\u{ef}ve \u{20ac}5\n\u{915}\u{93f}\u{930}\u{93e}\u{92f}\u{93e}\tnext\nline\n\
         Item\tPrice\nTea\t40\n\n[header]\nHeader"
    );
}

#[test]
fn excel_shows_texts_dates_and_columns() {
    let file = pack(&[
        ("_rels/.rels", &main_part("xl/workbook.xml")),
        (
            "xl/workbook.xml",
            r#"<workbook><sheets><sheet name="Rent" sheetId="1" r:id="r1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            &links(&[
                ("r1", "worksheet", "worksheets/sheet1.xml"),
                ("r2", "sharedStrings", "sharedStrings.xml"),
                ("r3", "styles", "styles.xml"),
            ]),
        ),
        (
            "xl/sharedStrings.xml",
            "<sst><si><t>Due</t></si><si><r><t>Zo</t></r><r><t>\u{eb}</t></r><rPh><t>no</t></rPh></si></sst>",
        ),
        (
            "xl/styles.xml",
            r#"<styleSheet><numFmts><numFmt numFmtId="164" formatCode="dd/mm/yyyy"/><numFmt numFmtId="165"
            formatCode="0 &quot;days&quot;"/></numFmts><cellStyleXfs><xf numFmtId="14"/></cellStyleXfs><cellXfs>
            <xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="165"/><xf numFmtId="22"/></cellXfs></styleSheet>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<worksheet><sheetData><row><c r="A1" t="s"><v>1 </v></c><c r="D1" t="s"><v>0</v></c></row>
            <row><c r="A2" s="1"><v>46381</v></c><c r="B2" s="2"><v>46381</v></c><c r="C2" s="3"><v>60000.75</v></c>
            <c r="D2"><v>0.10000000000000001</v></c><c r="E2" t="b"><v>1</v></c>
            <c r="F2" t="inlineStr"><is><t>in
cell</t></is></c><c r="G2" t="s"><v>99</v></c></row></sheetData></worksheet>"#,
        ),
    ]);
    assert_eq!(
        text(file).unwrap(),
        "[sheet Rent]\nZo\u{eb}\t\t\tDue\n2026-12-25\t46381\t2064-04-08 18:00\t0.1\tTRUE\tin cell"
    );
}

#[test]
fn slides_come_in_the_order_of_the_talk() {
    let slide = |t: &str| {
        format!(
            "<p:sld><a:p><a:r><a:t>{t}</a:t></a:r><a:fld type=\"slidenum\"><a:t>7</a:t></a:fld></a:p></p:sld>"
        )
    };
    let file = pack(&[
        ("_rels/.rels", &main_part("ppt/presentation.xml")),
        (
            "ppt/presentation.xml",
            r#"<p:presentation><p:sldIdLst><p:sldId id="256" r:id="b"/><p:sldId id="257" r:id="a"/></p:sldIdLst>
            </p:presentation>"#,
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            &links(&[("a", "slide", "slides/slide1.xml"), ("b", "slide", "slides/slide2.xml")]),
        ),
        ("ppt/slides/slide1.xml", &slide("Last")),
        ("ppt/slides/slide2.xml", &slide("First")),
        ("ppt/slides/_rels/slide1.xml.rels", &links(&[("n", "notesSlide", "../notes/n1.xml")])),
        ("ppt/notes/n1.xml", &slide("Say thanks")),
    ]);
    assert_eq!(text(file).unwrap(), "[slide 1]\nFirst\n\n[slide 2]\nLast\n\n[notes]\nSay thanks");
}

#[test]
fn opendocument_text_works() {
    let xml = "<office:document-content><office:text><text:tracked-changes><text:p>gone</text:p></text:tracked-changes>\
         <text:h>T\u{ed}tulo</text:h>\n <text:p>a<text:s text:c=\"2\"/>b<text:tab/>c</text:p><table:table-row>\
         <table:table-cell><text:p>x</text:p></table:table-cell><table:table-cell><text:p>y</text:p>\
         </table:table-cell></table:table-row></office:text></office:document-content>";
    let kind = "application/vnd.oasis.opendocument.text";
    assert_eq!(
        text(pack(&[("mimetype", kind), ("content.xml", xml)])).unwrap(),
        "T\u{ed}tulo\na  b\tc\nx\ty"
    );
}

#[test]
fn an_empty_document_is_not_an_unreadable_one() {
    assert_eq!(text(docx("<w:p/>")).as_deref(), Some(""));
    assert_eq!(text(docx("<w:p>")), None);
    assert_eq!(text(pack(&[("photo.jpg", "x")])), None);
    // Office puts a document with a password into another kind of file.
    assert!(!is_document(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]));
}

#[test]
fn hostile_xml_is_stopped() {
    let hello = "<w:p><w:r><w:t>hello</w:t></w:r></w:p>";
    let cut = Some("hello\n(some of this document could not be read)");
    assert_eq!(text(docx(&format!("{hello}{}", "<w:x>".repeat(100_000)))).as_deref(), cut);
    assert_eq!(text(docx(&format!("{hello}<w:p></w:t>"))).as_deref(), cut);
    let long = text(docx(&hello.repeat(500_000))).unwrap();
    assert!(long.len() < MAX_TEXT + 100 && long.ends_with("could not be read)"));

    let xml = "<!DOCTYPE d [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;\"><!ENTITY f SYSTEM \"file:///etc/passwd\">]>\
         <w:document><w:p><w:t>x&b;&f;y</w:t></w:p></w:document>";
    let file = pack(&[("_rels/.rels", &main_part("a.xml")), ("a.xml", xml)]);
    assert_eq!(text(file).as_deref(), Some("xy"));
}

#[test]
fn a_zip_bomb_is_stopped_by_its_real_size() {
    let body = format!("<w:p><w:r><w:t>hello</w:t></w:r></w:p>{}", " ".repeat(70 << 20));
    let mut file = docx(&body);
    drop(body);
    assert!(file.len() < 200_000);
    // The sizes in the list at the end and before the data both say 100 bytes.
    let list = file.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
    file[list + 24..list + 28].copy_from_slice(&100u32.to_le_bytes());
    let data = file.windows(4).rposition(|w| w == b"PK\x03\x04").unwrap();
    file[data + 22..data + 26].copy_from_slice(&100u32.to_le_bytes());
    assert_eq!(text(file).as_deref(), Some("hello\n(some of this document could not be read)"));
}

/// A PDF of these objects, numbered from 1. The first is the catalog.
fn pdf(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
    let (mut out, mut table) = (b"%PDF-1.7\n".to_vec(), String::new());
    for (i, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.extend(object);
        out.extend(b"\nendobj\n");
    }
    let (start, size) = (out.len(), objects.len() + 1);
    let end = format!(
        "xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<</Size {size}/Root 1 0 R{trailer}>>\n"
    );
    out.extend(end.bytes());
    out.extend(format!("startxref\n{start}\n%%EOF").bytes());
    out
}

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let head = format!("<<{dict}/Length {}>>\nstream\n", data.len());
    [head.as_bytes(), data, b"\nendstream"].concat()
}

/// A PDF with these page descriptions. `F` is Helvetica, and `H` has two Hindi letters.
fn pages(contents: &[Vec<u8>], more: &[Vec<u8>], trailer: &str) -> Vec<u8> {
    let kids: String = (0..contents.len()).map(|i| format!("{} 0 R ", 7 + i * 2)).collect();
    let map = "1 begincodespacerange <0000> <ffff> endcodespacerange 2 beginbfchar <0001> <0915> <0002> <0932> endbfchar";
    let mut objects = vec![
        b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
        format!("<</Type/Pages/Kids[{kids}]/Count {}>>", contents.len()).into_bytes(),
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".to_vec(),
        b"<</Type/Font/Subtype/Type0/BaseFont/X/Encoding/Identity-H/ToUnicode 5 0 R/DescendantFonts[<</Type/Font\
          /Subtype/CIDFontType2/BaseFont/X/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]>>"
            .to_vec(),
        stream("", map.as_bytes()),
        b"null".to_vec(),
    ];
    for (i, content) in contents.iter().enumerate() {
        let form = 7 + contents.len() * 2;
        objects.push(
            format!(
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents {} 0 R/Resources<</Font<</F 3 0 R/H 4 0 R>>\
                 /XObject<</X {form} 0 R>>>>>>",
                8 + i * 2
            )
            .into_bytes(),
        );
        objects.push(content.clone());
    }
    objects.extend_from_slice(more);
    pdf(&objects, trailer)
}

const HELLO: &[u8] = b"BT /F 12 Tf 50 700 Td (hello) Tj ET\n";

#[test]
fn pdf_pages_become_lines() {
    let first = b"BT /F 12 Tf 50 700 Td (Caf\xe9) Tj 0 -20 Td (Item) Tj 100 0 Td (Price) Tj -100 -20 Td (T) Tj (ea) Tj \
          100 0 Td [(4) 20 (0)] TJ ET BT /H 12 Tf 50 600 Td <00010002> Tj ET BT /F 12 Tf 50 500 Td [(two) -400 (words)] \
          TJ ET BT /F 12 Tf 50 500 Td [(two) -400 (words)] TJ ET";
    let mut packed = Vec::with_capacity(4000);
    Compress::new(Compression::default(), true)
        .compress_vec(first, &mut packed, FlushCompress::Finish)
        .unwrap();
    let file = pages(&[stream("/Filter/FlateDecode", &packed), stream("", b""), stream("", HELLO)], &[], "");
    assert_eq!(
        text(file).unwrap(),
        "[page 1]\nCaf\u{e9}\nItem\tPrice\nTea\t40\n\u{915}\u{932}\ntwo words\n\n[page 2]\n(no text on this page, it \
         may be a picture)\n\n[page 3]\nhello"
    );
}

#[test]
fn a_pdf_without_text_or_with_a_password_is_unreadable() {
    let picture =
        stream("/Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8", b"x");
    assert_eq!(text(pages(&[stream("", b"100 0 0 100 0 0 cm /X Do")], &[picture], "")), None);
    assert_eq!(text(pages(&[stream("", b"")], &[], "")), None);
    let key = "00".repeat(32);
    let lock = format!("/ID[<00><00>]/Encrypt<</Filter/Standard/V 1/R 2/P -4/O<{key}>/U<{key}>>>");
    assert_eq!(text(pages(&[stream("", HELLO)], &[], &lock)), None);
}

/// Data that unpacks to two gigabytes, without making those first.
fn bomb() -> Vec<u8> {
    let (mut block, mut deflate) = (Vec::with_capacity(1 << 16), Compress::new(Compression::best(), false));
    deflate.compress_vec(&vec![b' '; 1 << 20], &mut block, FlushCompress::Full).unwrap();
    // After a full flush nothing refers back, so the block can be repeated. The last bytes end the data.
    [block.repeat(2048), vec![3, 0]].concat()
}

#[test]
fn a_pdf_bomb_is_never_unpacked() {
    let (bomb, hello) = (bomb(), stream("", HELLO));
    let two = |second| text(pages(&[hello.clone(), second], &[b"/FlateDecode".to_vec()], ""));
    let cut = "[page 1]\nhello\n\n[page 2]\n(no text on this page, it may be a picture)\n(some of this document could \
               not be read)";
    // The second has its filter in another object, the third writes the name in another way.
    for dict in [
        "/Filter/FlateDecode",
        "/Filter 11 0 R",
        "/F#69lter[/Fl#61teDecode]",
        "/Subtype/Image/Filter/FlateDecode",
    ] {
        let found = two(stream(dict, &bomb)).unwrap();
        assert!(cut.starts_with(&found), "{dict}: {found}");
    }
    // The list of objects in a PDF can be packed as well, and is read before anything else.
    let objects = stream("/Type/ObjStm/N 1/First 5/Filter/FlateDecode", &bomb);
    assert_eq!(
        text(pages(std::slice::from_ref(&hello), &[objects], "")).unwrap(),
        "hello\n(some of this document could not be read)"
    );
}

#[test]
fn a_pdf_that_goes_in_circles_ends() {
    let form =
        "/Type/XObject/Subtype/Form/BBox[0 0 600 800]/Resources<</XObject<</X 9 0 R>>/Font<</F 3 0 R>>>>";
    let circle = pages(&[stream("", b"/X Do")], &[stream(form, &[HELLO, b"/X Do"].concat())], "");
    assert_eq!(text(circle).unwrap(), "hello");
    let pages = b"<</Type/Pages/Kids[2 0 R 2 0 R]/Count 9>>".to_vec();
    assert_eq!(text(pdf(&[b"<</Type/Catalog/Pages 2 0 R>>".to_vec(), pages], "")), None);
    let deep = [b"%PDF-1.7\n1 0 obj ".to_vec(), b"[".repeat(300_000)].concat();
    assert_eq!(text(deep), None);
}

#[test]
fn damaged_files_never_panic() {
    let pdf = pages(&[stream("", HELLO), stream("", HELLO)], &[], "");
    let mut random = 7u32;
    for whole in [pdf, docx("<w:p><w:r><w:t>hello</w:t></w:r></w:p>")] {
        for i in 0..150 {
            let mut file = whole.clone();
            for _ in 0..1 + i % 9 {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (random >> 8) as usize % file.len();
                file[at] = random as u8;
            }
            if i % 3 == 0 {
                file.truncate(whole.len() * i / 150);
            }
            // Called without the thread of its own, so a panic fails the test.
            if whole.starts_with(b"%PDF") {
                pdf::text(file)
            } else {
                office::text(file)
            };
        }
    }
}

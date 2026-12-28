//! Reading files that people hand to Backbone.

use std::{fs, io, path::Path};

/// Reads text in UTF-8 or UTF-16. Windows PowerShell 5 writes UTF-16 when output is redirected
/// with `>`, so `backbone doctor --json > profile.json` would otherwise not load.
pub fn read_text(path: &Path) -> io::Result<String> {
    decode(&fs::read(path)?)
}

fn decode(bytes: &[u8]) -> io::Result<String> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "the file is not text");
    let wide = |little: bool| {
        let units = bytes[2..].chunks_exact(2).map(|b| match little {
            true => u16::from_le_bytes([b[0], b[1]]),
            false => u16::from_be_bytes([b[0], b[1]]),
        });
        char::decode_utf16(units).collect::<Result<String, _>>().map_err(|_| bad())
    };
    match bytes {
        [0xff, 0xfe, ..] => wide(true),
        [0xfe, 0xff, ..] => wide(false),
        _ => {
            let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
            String::from_utf8(bytes.to_vec()).map_err(|_| bad())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_encoding_windows_tools_write_is_read() {
        let text = "{\"a\": 1}";
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode(text.as_bytes()).unwrap(), text);
        assert_eq!(decode(&[&[0xef, 0xbb, 0xbf], text.as_bytes()].concat()).unwrap(), text);
        assert_eq!(decode(&[&[0xff, 0xfe], &wide[..]].concat()).unwrap(), text);
        assert!(decode(&[0x80, 0x81]).is_err());
    }
}

use crate::store::redact;
use serde::Serialize;
use std::{fs::File, io::{Read, Seek, SeekFrom}, path::Path};

const READ_BYTES: u64 = 160 * 1024;
const PREVIEW_CHARS: usize = 28_000;

#[derive(Serialize)]
pub struct Attachment {
    name: String,
    text: String,
    truncated: bool,
}

pub fn read(path: &Path) -> Result<Attachment, String> {
    let name = path.file_name().and_then(|name|name.to_str()).ok_or("Nieprawidłowa nazwa pliku.")?;
    let mut file = File::open(path).map_err(|_|"Nie można otworzyć załącznika.")?;
    let metadata = file.metadata().map_err(|_|"Nie można odczytać informacji o pliku.")?;
    if !metadata.is_file() { return Err("Wybierz pojedynczy plik tekstowy.".into()); }

    let mut bom = [0; 3];
    let size = file.read(&mut bom).map_err(|_|"Nie można odczytać załącznika.")?;
    let bom = &bom[..size];
    let utf16 = if bom.starts_with(&[0xff, 0xfe]) { Some(true) }
        else if bom.starts_with(&[0xfe, 0xff]) { Some(false) } else { None };
    let start = metadata.len().saturating_sub(READ_BYTES);
    let offset = if utf16.is_some() { start - start % 2 } else { start };
    file.seek(SeekFrom::Start(offset)).map_err(|_|"Nie można odczytać fragmentu załącznika.")?;
    let mut bytes = Vec::new();
    file.take(READ_BYTES + 1).read_to_end(&mut bytes).map_err(|_|"Nie można odczytać załącznika.")?;
    let text = decode(&bytes, utf16, offset > 0)?;
    if text.trim().is_empty() || text.contains('\0') { return Err("Plik jest pusty lub zawiera dane binarne.".into()); }
    let tail = text.char_indices().rev().nth(PREVIEW_CHARS - 1).map(|(i,_)|i).unwrap_or(0);
    Ok(Attachment {
        name: redact(name), text: redact(&text[tail..]),
        truncated: offset > 0 || tail > 0,
    })
}

fn decode(bytes: &[u8], utf16: Option<bool>, cropped: bool) -> Result<String, String> {
    let invalid = "Załącznik musi być plikiem tekstowym UTF-8 lub UTF-16 z BOM.";
    if let Some(little_endian) = utf16 {
        let bytes = if cropped { bytes } else { bytes.get(2..).ok_or(invalid)? };
        if bytes.len() % 2 != 0 { return Err(invalid.into()); }
        let units = bytes.chunks_exact(2).map(|pair| {
            if little_endian { u16::from_le_bytes([pair[0], pair[1]]) }
            else { u16::from_be_bytes([pair[0], pair[1]]) }
        }).collect::<Vec<_>>();
        let skip = usize::from(cropped && units.first().is_some_and(|unit| (0xdc00..=0xdfff).contains(unit)));
        return String::from_utf16(&units[skip..]).map_err(|_|invalid.into());
    }
    let start = if cropped { bytes.iter().take_while(|byte| *byte & 0xc0 == 0x80).count() } else { 0 };
    let bytes = &bytes[start..];
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    String::from_utf8(bytes.to_vec()).map_err(|_|invalid.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_log_keeps_last_characters_and_redacts_recognizable_tokens() {
        let path = std::env::temp_dir().join(format!("attachment-{}.log", crate::store::id()));
        let text = format!("BEGIN\n{}\nEND sk-or-fixture-secret-12345", "ą".repeat(100_000));
        std::fs::write(&path, text).unwrap();
        let selected = read(&path).unwrap();
        assert!(selected.truncated);
        assert!(!selected.text.contains("BEGIN"));
        assert!(selected.text.ends_with("END [TOKEN UKRYTY]"));
        assert!(selected.text.chars().count() <= PREVIEW_CHARS);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn decodes_windows_utf16_with_bom() {
        let path = std::env::temp_dir().join(format!("attachment-{}.txt", crate::store::id()));
        let bytes = [0xff, 0xfe].into_iter().chain("Zażółć".encode_utf16().flat_map(u16::to_le_bytes)).collect::<Vec<_>>();
        std::fs::write(&path, bytes).unwrap();
        let selected = read(&path).unwrap();
        assert_eq!(selected.text,"Zażółć");
        assert!(!selected.truncated);
        std::fs::remove_file(path).unwrap();
    }
}


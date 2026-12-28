//! Text file encoding detection, decoding, and legacy text diff fallback.
//!
//! Lore's own diff pipeline only treats UTF-8 and BOM-marked UTF-16 as text.
//! The desktop client also presents legacy-encoded text (for example CP949 /
//! EUC-KR, Shift_JIS, GBK, or Windows-1252) as text. This module owns the
//! shared detection and decoding rules so classification, inline reads,
//! previews, and diff fallback agree on the same encoding.

use std::borrow::Cow;

use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8};

pub(super) const LABEL_UTF8: &str = "UTF-8";
pub(super) const LABEL_UTF8_BOM: &str = "UTF-8 BOM";
pub(super) const LABEL_UTF16_LE: &str = "UTF-16 LE";
pub(super) const LABEL_UTF16_BE: &str = "UTF-16 BE";
pub(super) const LABEL_UTF32_LE: &str = "UTF-32 LE";
pub(super) const LABEL_UTF32_BE: &str = "UTF-32 BE";

/// Upper bound of bytes fed to the statistical legacy-encoding detector.
pub(super) const LEGACY_DETECTION_LIMIT: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Utf16Order {
    Little,
    Big,
}

impl Utf16Order {
    pub(super) const fn encoding_kind(self) -> TextEncodingKind {
        match self {
            Self::Little => TextEncodingKind::Utf16Le,
            Self::Big => TextEncodingKind::Utf16Be,
        }
    }
}

/// A detected text encoding, including the byte-order-mark variants the UI
/// reports separately from plain UTF-8.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TextEncodingKind {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Utf32Le,
    Utf32Be,
    Legacy(&'static Encoding),
}

impl TextEncodingKind {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Utf8 => LABEL_UTF8,
            Self::Utf8Bom => LABEL_UTF8_BOM,
            Self::Utf16Le => LABEL_UTF16_LE,
            Self::Utf16Be => LABEL_UTF16_BE,
            Self::Utf32Le => LABEL_UTF32_LE,
            Self::Utf32Be => LABEL_UTF32_BE,
            Self::Legacy(encoding) => encoding.name(),
        }
    }

    pub(super) fn is_utf8_like(self) -> bool {
        matches!(self, Self::Utf8 | Self::Utf8Bom)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct DecodedText {
    pub(super) text: String,
    pub(super) encoding: TextEncodingKind,
}

/// Returns the byte-order mark encoding and its length, if `bytes` starts with
/// one. UTF-32 marks are checked before UTF-16 so `FF FE 00 00` is not read as
/// UTF-16 LE.
pub(super) fn split_bom(bytes: &[u8]) -> Option<(TextEncodingKind, usize)> {
    if bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
        return Some((TextEncodingKind::Utf32Be, 4));
    }
    if bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
        return Some((TextEncodingKind::Utf32Le, 4));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Some((TextEncodingKind::Utf8Bom, 3));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Some((TextEncodingKind::Utf16Be, 2));
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Some((TextEncodingKind::Utf16Le, 2));
    }
    None
}

/// Detects BOM-less UTF-16 using the alternating NUL distribution of ASCII
/// text. This matches the classification heuristic used before encoding
/// support was added, but also reports the byte order for decoding.
pub(super) fn detect_utf16_without_bom(sample: &[u8]) -> Option<Utf16Order> {
    let pair_count = sample.len() / 2;
    if pair_count < 4 {
        return None;
    }

    let mut even_zero = 0usize;
    let mut odd_zero = 0usize;
    let mut even_text = 0usize;
    let mut odd_text = 0usize;
    for pair in sample.chunks_exact(2) {
        even_zero += usize::from(pair[0] == 0);
        odd_zero += usize::from(pair[1] == 0);
        even_text += usize::from(is_ascii_text_byte(pair[0]));
        odd_text += usize::from(is_ascii_text_byte(pair[1]));
    }

    let dominant_threshold = pair_count * 3 / 4;
    let sparse_threshold = (pair_count / 20).max(1);
    let text_threshold = pair_count * 3 / 4;
    if odd_zero >= dominant_threshold
        && even_zero <= sparse_threshold
        && even_text >= text_threshold
    {
        return Some(Utf16Order::Little);
    }
    if even_zero >= dominant_threshold && odd_zero <= sparse_threshold && odd_text >= text_threshold
    {
        return Some(Utf16Order::Big);
    }
    None
}

fn is_ascii_text_byte(byte: u8) -> bool {
    byte.is_ascii_graphic() || matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

/// Whether `bytes` is valid UTF-8 text, allowing a codepoint cut short at the
/// end of an incomplete sample.
pub(super) fn is_utf8_text_sample(sample: &[u8], sample_complete: bool) -> bool {
    match std::str::from_utf8(sample) {
        Ok(_) => true,
        Err(error)
            if !sample_complete
                && error.error_len().is_none()
                && error.valid_up_to() > 0
                && std::str::from_utf8(&sample[..error.valid_up_to()]).is_ok() =>
        {
            true
        }
        Err(_) => false,
    }
}

/// Guesses a legacy encoding for bytes that are not valid UTF-8 and validates
/// that the guess decodes cleanly into plausible text.
pub(super) fn guess_legacy_encoding(bytes: &[u8], complete: bool) -> Option<&'static Encoding> {
    if bytes.is_empty() {
        return None;
    }
    let sample = if bytes.len() > LEGACY_DETECTION_LIMIT {
        &bytes[..LEGACY_DETECTION_LIMIT]
    } else {
        bytes
    };
    let sample_complete = complete && sample.len() == bytes.len();

    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(sample, sample_complete);
    let encoding = detector.guess(None, chardetng::Utf8Detection::Deny);
    if encoding == UTF_8
        || encoding == UTF_16LE
        || encoding == UTF_16BE
        || encoding == encoding_rs::REPLACEMENT
    {
        return None;
    }

    let decoded = decode_without_errors(encoding, sample, sample_complete)?;
    if !decoded_is_plausible_text(&decoded) {
        return None;
    }
    Some(encoding)
}

fn decode_without_errors(
    encoding: &'static Encoding,
    bytes: &[u8],
    complete: bool,
) -> Option<String> {
    // For an incomplete classification sample, the last few bytes may be a
    // truncated multi-byte character. Try trimming up to the longest UTF-8
    // sequence tail before refusing the candidate encoding.
    let max_trim = if complete { 0 } else { 3.min(bytes.len()) };
    for trim in 0..=max_trim {
        let prefix = &bytes[..bytes.len() - trim];
        if let Some(text) = encoding.decode_without_bom_handling_and_without_replacement(prefix) {
            return Some(text.into_owned());
        }
    }
    None
}

/// Common-sense text guard used after decoding a legacy guess. Binary data can
/// occasionally pass a single-byte decoder without errors; reject NULs,
/// replacement characters, and excessive control characters like the raw-byte
/// classifier does.
pub(super) fn decoded_is_plausible_text(text: &str) -> bool {
    if text.is_empty() || text.contains('\0') || text.contains('\u{FFFD}') {
        return false;
    }
    let mut suspicious = 0usize;
    let mut total = 0usize;
    for character in text.chars() {
        total += 1;
        if character.is_control() && !matches!(character, '\t' | '\n' | '\r' | '\u{000C}') {
            suspicious += 1;
        }
    }
    suspicious <= 2 && suspicious.saturating_mul(100) <= total.max(1)
}

fn decode_utf16_lossy(bytes: &[u8], order: Utf16Order) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|pair| match order {
        Utf16Order::Little => u16::from_le_bytes(*pair),
        Utf16Order::Big => u16::from_be_bytes(*pair),
    });
    char::decode_utf16(units)
        .map(|unit| unit.unwrap_or('\u{FFFD}'))
        .collect()
}

fn decode_utf32_lossy(bytes: &[u8], big_endian: bool) -> String {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .filter_map(|chunk| {
            let value = if big_endian {
                u32::from_be_bytes(*chunk)
            } else {
                u32::from_le_bytes(*chunk)
            };
            Some(char::from_u32(value).unwrap_or('\u{FFFD}'))
        })
        .collect()
}

/// Detects text encoding for arbitrary file bytes and decodes them to UTF-8.
/// Returns `None` when the bytes look binary or cannot be decoded as text.
pub(super) fn decode_text_for_client(bytes: &[u8]) -> Option<DecodedText> {
    if bytes.is_empty() {
        return Some(DecodedText {
            text: String::new(),
            encoding: TextEncodingKind::Utf8,
        });
    }

    if let Some((encoding, bom_length)) = split_bom(bytes) {
        let payload = &bytes[bom_length..];
        let text = match encoding {
            TextEncodingKind::Utf8Bom => String::from_utf8_lossy(payload).into_owned(),
            TextEncodingKind::Utf16Le => decode_utf16_lossy(payload, Utf16Order::Little),
            TextEncodingKind::Utf16Be => decode_utf16_lossy(payload, Utf16Order::Big),
            TextEncodingKind::Utf32Le => decode_utf32_lossy(payload, false),
            TextEncodingKind::Utf32Be => decode_utf32_lossy(payload, true),
            _ => unreachable!("split_bom only returns BOM-marked encodings"),
        };
        return Some(DecodedText { text, encoding });
    }

    if let Some(order) = detect_utf16_without_bom(bytes) {
        return Some(DecodedText {
            text: decode_utf16_lossy(bytes, order),
            encoding: order.encoding_kind(),
        });
    }

    if bytes.contains(&0) {
        return None;
    }

    if let Ok(text) = std::str::from_utf8(bytes) {
        if !decoded_is_plausible_text(text) {
            return None;
        }
        return Some(DecodedText {
            text: text.to_owned(),
            encoding: TextEncodingKind::Utf8,
        });
    }

    let encoding = guess_legacy_encoding(bytes, true)?;
    let text = decode_without_errors(encoding, bytes, true)?;
    if !decoded_is_plausible_text(&text) {
        return None;
    }
    Some(DecodedText {
        text,
        encoding: TextEncodingKind::Legacy(encoding),
    })
}

/// Rewrites non-UTF-8 decodable text (for example a CP949 CSV file) to UTF-8
/// so frontend table/text previews can consume it. Returns `None` when the
/// bytes are already UTF-8 or are not decodable text.
pub(crate) fn transcode_legacy_text_to_utf8(bytes: &[u8]) -> Option<Vec<u8>> {
    if let Some((encoding, _)) = split_bom(bytes) {
        if encoding.is_utf8_like() {
            return None;
        }
    } else if !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok() {
        return None;
    }
    let decoded = decode_text_for_client(bytes)?;
    if decoded.encoding.is_utf8_like() {
        return None;
    }
    Some(decoded.text.into_bytes())
}

/// Re-encodes edited text using the encoding of the file it replaces, so
/// conflict resolution does not silently convert legacy files to UTF-8.
pub(super) fn encode_text_preserving_encoding(content: &str, original: &[u8]) -> Vec<u8> {
    if let Some((encoding, _)) = split_bom(original) {
        match encoding {
            TextEncodingKind::Utf8Bom => {
                let mut out = Vec::with_capacity(content.len() + 3);
                out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
                out.extend_from_slice(content.as_bytes());
                return out;
            }
            TextEncodingKind::Utf16Le => return encode_utf16_with_bom(content, Utf16Order::Little),
            TextEncodingKind::Utf16Be => return encode_utf16_with_bom(content, Utf16Order::Big),
            TextEncodingKind::Utf32Le => return encode_utf32_with_bom(content, false),
            TextEncodingKind::Utf32Be => return encode_utf32_with_bom(content, true),
            _ => {}
        }
    }

    if let Some(order) = detect_utf16_without_bom(original) {
        return encode_utf16(content, order);
    }

    if std::str::from_utf8(original).is_ok() {
        return content.as_bytes().to_vec();
    }

    if let Some(encoding) = guess_legacy_encoding(original, true) {
        let (bytes, _, _) = encoding.encode(content);
        return bytes.into_owned();
    }

    content.as_bytes().to_vec()
}

fn encode_utf16(content: &str, order: Utf16Order) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() * 2);
    for unit in content.encode_utf16() {
        match order {
            Utf16Order::Little => out.extend_from_slice(&unit.to_le_bytes()),
            Utf16Order::Big => out.extend_from_slice(&unit.to_be_bytes()),
        }
    }
    out
}

fn encode_utf16_with_bom(content: &str, order: Utf16Order) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() * 2 + 2);
    match order {
        Utf16Order::Little => out.extend_from_slice(&[0xFF, 0xFE]),
        Utf16Order::Big => out.extend_from_slice(&[0xFE, 0xFF]),
    }
    out.extend_from_slice(&encode_utf16(content, order));
    out
}

fn encode_utf32_with_bom(content: &str, big_endian: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() * 4 + 4);
    if big_endian {
        out.extend_from_slice(&[0x00, 0x00, 0xFE, 0xFF]);
    } else {
        out.extend_from_slice(&[0xFF, 0xFE, 0x00, 0x00]);
    }
    for character in content.chars() {
        let value = character as u32;
        if big_endian {
            out.extend_from_slice(&value.to_be_bytes());
        } else {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct TextPatchOptions {
    pub(super) context_lines: u32,
    pub(super) ignore_whitespace_eol: bool,
    pub(super) ignore_whitespace_inline: bool,
}

/// Builds a unified patch for decoded text sides matching Lore's patch format.
/// Returns `None` when both sides are equivalent under the selected options.
pub(super) fn build_text_patch(
    old: &str,
    new: &str,
    from_label: &str,
    to_label: &str,
    options: TextPatchOptions,
) -> Option<String> {
    if options.ignore_whitespace_eol || options.ignore_whitespace_inline {
        return format_patch_preserving_originals(
            old,
            new,
            from_label,
            to_label,
            options.context_lines,
            options.ignore_whitespace_eol,
            options.ignore_whitespace_inline,
        );
    }

    let patch = diffy::DiffOptions::new()
        .set_context_len(options.context_lines as usize)
        .create_patch(old, new);
    let formatted = diffy::PatchFormatter::new()
        .suppress_blank_empty(false)
        .fmt_patch(&patch)
        .to_string();
    if formatted.ends_with("+++ modified\n") {
        return None;
    }
    Some(
        formatted
            .replacen("--- original", &format!("--- {from_label}"), 1)
            .replacen("+++ modified", &format!("+++ {to_label}"), 1),
    )
}

fn format_patch_preserving_originals(
    old: &str,
    new: &str,
    from_label: &str,
    to_label: &str,
    context_lines: u32,
    ignore_eol: bool,
    ignore_inline: bool,
) -> Option<String> {
    let old_lines: Vec<&str> = old.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = new.split_inclusive('\n').collect();

    let old_norm = normalise_text(old, ignore_eol, ignore_inline);
    let new_norm = normalise_text(new, ignore_eol, ignore_inline);

    let patch = diffy::DiffOptions::new()
        .set_context_len(context_lines as usize)
        .create_patch(&old_norm, &new_norm);
    if patch.hunks().is_empty() {
        return None;
    }

    let mut out = String::new();
    out.push_str(&format!("--- {from_label}\n+++ {to_label}\n"));
    for hunk in patch.hunks() {
        out.push_str(&format!(
            "@@ -{} +{} @@\n",
            hunk.old_range(),
            hunk.new_range()
        ));
        let mut old_index = hunk.old_range().start();
        let mut new_index = hunk.new_range().start();
        for line in hunk.lines() {
            match line {
                diffy::Line::Context(_) => {
                    write_patch_line(&mut out, ' ', line_at(&old_lines, old_index));
                    old_index += 1;
                    new_index += 1;
                }
                diffy::Line::Delete(_) => {
                    write_patch_line(&mut out, '-', line_at(&old_lines, old_index));
                    old_index += 1;
                }
                diffy::Line::Insert(_) => {
                    write_patch_line(&mut out, '+', line_at(&new_lines, new_index));
                    new_index += 1;
                }
            }
        }
    }
    Some(out)
}

fn normalise_text(text: &str, ignore_eol: bool, ignore_inline: bool) -> Cow<'_, str> {
    if !ignore_eol && !ignore_inline {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        push_normalised_line(&mut out, line, ignore_eol, ignore_inline);
    }
    Cow::Owned(out)
}

fn push_normalised_line(out: &mut String, line: &str, ignore_eol: bool, ignore_inline: bool) {
    let (content, terminator) = match line.strip_suffix('\n') {
        Some(rest) => (rest, "\n"),
        None => (line, ""),
    };

    let start = out.len();
    if ignore_inline {
        let mut in_whitespace = false;
        for character in content.chars() {
            if character == ' ' || character == '\t' || character == '\r' {
                if !in_whitespace {
                    out.push(' ');
                    in_whitespace = true;
                }
            } else {
                out.push(character);
                in_whitespace = false;
            }
        }
    } else {
        out.push_str(content);
    }

    if ignore_eol {
        let trimmed_len = out[start..].trim_end_matches([' ', '\t', '\r']).len();
        out.truncate(start + trimmed_len);
    }

    out.push_str(terminator);
}

fn line_at<'a>(lines: &[&'a str], number: usize) -> &'a str {
    lines.get(number.saturating_sub(1)).copied().unwrap_or("")
}

fn write_patch_line(out: &mut String, sign: char, line: &str) {
    out.push(sign);
    out.push_str(line);
    if !line.ends_with('\n') {
        out.push('\n');
        out.push_str("\\ No newline at end of file\n");
    }
}

/// Builds a patch for a binary-marked diff event when both sides decode as
/// text. `header` carries Lore's move header (`move from ...\nmove to ...\n`)
/// when the change is a move.
pub(super) fn build_decoded_text_patch(
    old: Option<&[u8]>,
    new: Option<&[u8]>,
    from_label: &str,
    to_label: &str,
    header: Option<&str>,
    options: TextPatchOptions,
) -> Option<String> {
    let old_text = match old {
        Some(bytes) => decode_text_for_client(bytes)?.text,
        None => String::new(),
    };
    let new_text = match new {
        Some(bytes) => decode_text_for_client(bytes)?.text,
        None => String::new(),
    };
    let body = build_text_patch(&old_text, &new_text, from_label, to_label, options);
    match (header, body) {
        (Some(header), Some(body)) => Some(format!("{header}{body}")),
        (Some(header), None) => Some(header.to_owned()),
        (None, Some(body)) => Some(body),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn korean_sample() -> String {
        // ASCII escapes keep this source file ASCII while producing Korean text
        // that exercises the CP949/EUC-KR decoder.
        "// \u{D55C}\u{AE00} \u{C804}\u{CCB4} \u{C8FC}\u{C11D}\n// \u{C774} \u{D30C}\u{C77C}\u{C740} \u{D14C}\u{C2A4}\u{D2B8} \u{D30C}\u{C77C}\u{C785}\u{B2C8}\u{B2E4}.\n"
            .to_owned()
    }

    #[test]
    fn decodes_utf8_and_strips_bom() {
        let plain = decode_text_for_client(b"plain text\n").unwrap();
        assert_eq!(plain.text, "plain text\n");
        assert_eq!(plain.encoding, TextEncodingKind::Utf8);
        assert_eq!(plain.encoding.label(), "UTF-8");

        let bom = decode_text_for_client(b"\xef\xbb\xbfplain text\n").unwrap();
        assert_eq!(bom.text, "plain text\n");
        assert_eq!(bom.encoding, TextEncodingKind::Utf8Bom);
        assert_eq!(bom.encoding.label(), "UTF-8 BOM");
    }

    #[test]
    fn decodes_utf16_with_and_without_bom() {
        let le: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("hi\n".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        let decoded = decode_text_for_client(&le).unwrap();
        assert_eq!(decoded.text, "hi\n");
        assert_eq!(decoded.encoding, TextEncodingKind::Utf16Le);

        let be: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain("hi\n".encode_utf16().flat_map(u16::to_be_bytes))
            .collect();
        let decoded = decode_text_for_client(&be).unwrap();
        assert_eq!(decoded.text, "hi\n");
        assert_eq!(decoded.encoding, TextEncodingKind::Utf16Be);

        let bomless: Vec<u8> = "hello world\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let decoded = decode_text_for_client(&bomless).unwrap();
        assert_eq!(decoded.text, "hello world\n");
        assert_eq!(decoded.encoding, TextEncodingKind::Utf16Le);
    }

    #[test]
    fn detects_and_decodes_euc_kr_text() {
        let source = korean_sample();
        let (encoded, _, had_errors) = encoding_rs::EUC_KR.encode(&source);
        assert!(!had_errors);
        let decoded = decode_text_for_client(&encoded).unwrap();
        assert_eq!(decoded.text, source);
        assert_eq!(decoded.encoding.label(), "EUC-KR");

        let sample = &encoded[..encoded.len() - 1];
        assert!(guess_legacy_encoding(sample, false).is_some());
    }

    #[test]
    fn detects_and_decodes_windows_1252_text() {
        let bytes = b"caf\xe9 \x97 na\xefve r\xe9sum\xe9\n";
        let decoded = decode_text_for_client(bytes).unwrap();
        assert_eq!(
            decoded.text,
            "caf\u{e9} \u{2014} na\u{ef}ve r\u{e9}sum\u{e9}\n"
        );
        assert_eq!(decoded.encoding.label(), "windows-1252");
    }

    #[test]
    fn rejects_binary_and_nul_bytes() {
        assert!(decode_text_for_client(b"plain\0payload").is_none());
        assert!(decode_text_for_client(&[1, 2, 3, 4, b'a']).is_none());
    }

    #[test]
    fn transcodes_non_utf8_text_only() {
        let source = korean_sample();
        let (encoded, _, _) = encoding_rs::EUC_KR.encode(&source);
        let transcoded = transcode_legacy_text_to_utf8(&encoded).unwrap();
        assert_eq!(String::from_utf8(transcoded).unwrap(), source);
        assert!(transcode_legacy_text_to_utf8(source.as_bytes()).is_none());

        let utf16: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("a,b\n1,2\n".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        let transcoded_utf16 = transcode_legacy_text_to_utf8(&utf16).unwrap();
        assert_eq!(String::from_utf8(transcoded_utf16).unwrap(), "a,b\n1,2\n");
    }

    #[test]
    fn preserves_legacy_encoding_when_encoding_edited_text() {
        let source = korean_sample();
        let (encoded, _, _) = encoding_rs::EUC_KR.encode(&source);
        let edited = format!("{source}// edited\n");
        let written = encode_text_preserving_encoding(&edited, &encoded);
        let decoded = decode_text_for_client(&written).unwrap();
        assert_eq!(decoded.text, edited);
        assert_eq!(decoded.encoding.label(), "EUC-KR");
    }

    #[test]
    fn builds_unified_patch_with_headers_and_hunks() {
        let patch = build_text_patch(
            "first\nsecond\n",
            "first\nSECOND\n",
            "a.txt@1",
            "a.txt",
            TextPatchOptions::default(),
        )
        .expect("modified lines produce a patch");
        assert!(patch.starts_with("--- a.txt@1\n+++ a.txt\n"));
        assert!(patch.contains("@@ "));
        assert!(patch.contains("-second\n"));
        assert!(patch.contains("+SECOND\n"));

        assert!(build_text_patch(
            "same\n",
            "same\n",
            "a.txt@1",
            "a.txt",
            TextPatchOptions::default()
        )
        .is_none());
    }

    #[test]
    fn ignores_whitespace_when_requested() {
        let options = TextPatchOptions {
            context_lines: 3,
            ignore_whitespace_eol: true,
            ignore_whitespace_inline: false,
        };
        assert!(build_text_patch("line \n", "line\n", "a.txt@1", "a.txt", options).is_none());
    }
}

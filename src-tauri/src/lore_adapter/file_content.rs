//! 文件内容的有界文本/二进制分类。
//!
//! 这里判断的是“内容是否适合文本 Diff”，不是“客户端是否拥有这种格式的专用预览器”。
//! 后者继续由 `asset_preview` 的受审计白名单负责，不能因为通用探测认为某份内容是二进制
//! 就自动把未知格式交给解析器。

use std::{
    fs::File,
    io::{self, Read},
};

use serde::Serialize;

use super::text_encoding::{
    detect_utf16_without_bom, guess_legacy_encoding, is_utf8_text_sample, split_bom, LABEL_UTF8,
};

/// 单次分类最多读取的正文大小。
///
/// Status 可能包含成千上万个文件，因此采样预算必须是与文件总大小无关的常量。64 KiB
/// 足以覆盖常见 magic、BOM、文本编码与控制字符分布，同时不会把大型资产带入 IPC。
pub(super) const FILE_CONTENT_SAMPLE_LIMIT: usize = 64 * 1024;

/// 文件内容是否适合文本 Diff。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileContentKind {
    Text,
    Binary,
    Unknown,
}

/// 分类结论所依据的证据。
///
/// 该字段帮助前端区分“已看到内容”和“列表阶段尚未读取内容”，也让诊断日志无需重新猜测
/// 为什么某个文件被分流。新增来源不会改变 `kind` 的稳定语义。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileContentClassificationSource {
    Empty,
    Bom,
    Signature,
    Utf8,
    Utf16,
    LegacyEncoding,
    ControlBytes,
    InvalidEncoding,
    Deferred,
    Unavailable,
    ChangedDuringRead,
}

/// 跨 IPC 使用的结构化内容分类。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileContentClassification {
    pub kind: FileContentKind,
    pub source: FileContentClassificationSource,
    /// Detected text encoding label (for example `UTF-8`, `UTF-16 LE`, `EUC-KR`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<&'static str>,
}

impl FileContentClassification {
    pub(super) const fn text(source: FileContentClassificationSource) -> Self {
        Self {
            kind: FileContentKind::Text,
            source,
            encoding: None,
        }
    }

    pub(super) const fn text_with_encoding(
        source: FileContentClassificationSource,
        encoding: &'static str,
    ) -> Self {
        Self {
            kind: FileContentKind::Text,
            source,
            encoding: Some(encoding),
        }
    }

    pub(super) const fn binary(source: FileContentClassificationSource) -> Self {
        Self {
            kind: FileContentKind::Binary,
            source,
            encoding: None,
        }
    }

    pub(super) const fn unknown(source: FileContentClassificationSource) -> Self {
        Self {
            kind: FileContentKind::Unknown,
            source,
            encoding: None,
        }
    }

    /// 未读取正文的文件树、暂存项和缺少可靠样本的变更都显式表示“尚未探测”。
    pub(super) const fn deferred() -> Self {
        Self::unknown(FileContentClassificationSource::Deferred)
    }
}

/// 对工作区普通文件执行固定预算采样。
///
/// 调用方必须在进入这里前完成仓库相对路径、普通文件和符号链接越界校验。函数使用已经
/// 打开的句柄复核读取前后长度；若文件在采样期间缩放，则宁可返回 `unknown`，也不把来自
/// 两个时刻的状态拼成一个确定结论。
pub(super) fn classify_file_content(
    file: &mut File,
    initial_size: u64,
    sample: &mut Vec<u8>,
) -> io::Result<FileContentClassification> {
    let requested = initial_size.min(FILE_CONTENT_SAMPLE_LIMIT as u64);
    // 同一轮 Status 复用调用方的缓冲。清空有效长度后再读，较短的下一个文件
    // 不会混入上一个文件的尾部，行内文本读取也可以直接复用这段前缀。
    sample.clear();
    file.take(requested).read_to_end(sample)?;
    if sample.len() as u64 != requested || file.metadata()?.len() != initial_size {
        return Ok(FileContentClassification::unknown(
            FileContentClassificationSource::ChangedDuringRead,
        ));
    }
    Ok(classify_content_sample(sample, initial_size == requested))
}

/// 只补齐已经通过大小检查的正文。文本入口使用同一文件句柄保留分类前缀，
/// 资产入口从空前缀开始。按已知长度限读，写入中的文件不能无限放大读取量，
/// 缩短或增长都明确失败，避免把截断文本当作可写回的完整冲突内容。
pub(super) fn complete_workspace_read(
    mut file: File,
    expected_size: u64,
    mut bytes: Vec<u8>,
) -> io::Result<Vec<u8>> {
    let remaining = expected_size
        .checked_sub(bytes.len() as u64)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Workspace prefix exceeds file size",
            )
        })?;
    if remaining > 0 {
        let additional = usize::try_from(remaining).map_err(io::Error::other)?;
        bytes
            .try_reserve_exact(additional)
            .map_err(io::Error::other)?;
        (&mut file).take(remaining).read_to_end(&mut bytes)?;
    }
    if bytes.len() as u64 != expected_size || file.metadata()?.len() != expected_size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Workspace file size changed while reading",
        ));
    }
    Ok(bytes)
}

/// 仅根据一份有界样本分类；`sample_complete` 表示样本是否覆盖完整文件。
pub(super) fn classify_content_sample(
    sample: &[u8],
    sample_complete: bool,
) -> FileContentClassification {
    if sample.is_empty() {
        return if sample_complete {
            FileContentClassification::text(FileContentClassificationSource::Empty)
        } else {
            FileContentClassification::unknown(FileContentClassificationSource::ChangedDuringRead)
        };
    }

    // UTF-32 BOM 必须先于 UTF-16 检查，因为 UTF-32LE 同样以 FF FE 开头。
    if let Some((encoding, _)) = split_bom(sample) {
        return FileContentClassification::text_with_encoding(
            FileContentClassificationSource::Bom,
            encoding.label(),
        );
    }

    // 少量稳定 magic 用于覆盖“头部本身是合法 ASCII”的二进制容器，例如 PDF、ZIP 和
    // Blender。其余格式仍由通用 NUL、控制字符和编码检查处理，不再维护扩展名全集。
    if has_known_binary_signature(sample) {
        return FileContentClassification::binary(FileContentClassificationSource::Signature);
    }

    // 无 BOM 的 UTF-16 ASCII/Latin 文本会呈现稳定的隔字节零分布。必须先识别它，否则
    // 通用 NUL 规则会把常见 Windows 文本错误归为二进制。
    if let Some(order) = detect_utf16_without_bom(sample) {
        return FileContentClassification::text_with_encoding(
            FileContentClassificationSource::Utf16,
            order.encoding_kind().label(),
        );
    }

    if sample.contains(&0) || has_excessive_control_bytes(sample) {
        return FileContentClassification::binary(FileContentClassificationSource::ControlBytes);
    }

    if is_utf8_text_sample(sample, sample_complete) {
        return FileContentClassification::text_with_encoding(
            FileContentClassificationSource::Utf8,
            LABEL_UTF8,
        );
    }

    if let Some(encoding) = guess_legacy_encoding(sample, sample_complete) {
        return FileContentClassification::text_with_encoding(
            FileContentClassificationSource::LegacyEncoding,
            encoding.name(),
        );
    }

    FileContentClassification::unknown(FileContentClassificationSource::InvalidEncoding)
}

fn has_known_binary_signature(sample: &[u8]) -> bool {
    const SIGNATURES: &[&[u8]] = &[
        b"\x89PNG\r\n\x1a\n",
        b"\xff\xd8\xff",
        b"GIF87a",
        b"GIF89a",
        b"%PDF-",
        b"PK\x03\x04",
        b"PK\x05\x06",
        b"PK\x07\x08",
        b"7z\xbc\xaf\x27\x1c",
        b"Rar!\x1a\x07",
        b"\x7fELF",
        b"MZ",
        b"\0asm",
        b"SQLite format 3\0",
        b"RIFF",
        b"OggS",
        b"fLaC",
        b"BLENDER",
        b"Kaydara FBX Binary  \0",
        b"\xabKTX 20\xbb\r\n\x1a\n",
        b"DDS ",
        b"\x1f\x8b",
        b"BZh",
        b"\xfd7zXZ\0",
    ];

    SIGNATURES
        .iter()
        .any(|signature| sample.starts_with(signature))
}

fn has_excessive_control_bytes(sample: &[u8]) -> bool {
    let suspicious = sample
        .iter()
        .filter(|byte| {
            let byte = **byte;
            (byte < 0x20 && !matches!(byte, b'\t' | b'\n' | b'\r' | 0x0c)) || byte == 0x7f
        })
        .count();
    suspicious > 2 && suspicious.saturating_mul(100) > sample.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_utf8_text_without_an_extension_hint() {
        assert_eq!(
            classify_content_sample("自定义配置=true\n".as_bytes(), true),
            FileContentClassification::text_with_encoding(
                FileContentClassificationSource::Utf8,
                "UTF-8"
            )
        );
    }

    #[test]
    fn classifies_bom_and_bomless_utf16_as_text() {
        let bom = classify_content_sample(&[0xff, 0xfe, b'a', 0, b'\n', 0], true);
        assert_eq!(bom.kind, FileContentKind::Text);
        assert_eq!(bom.encoding, Some("UTF-16 LE"));
        let bomless = classify_content_sample(&[b'a', 0, b'b', 0, b'c', 0, b'\n', 0], true);
        assert_eq!(bomless.source, FileContentClassificationSource::Utf16);
        assert_eq!(bomless.encoding, Some("UTF-16 LE"));
    }

    #[test]
    fn classifies_ascii_header_binary_formats_by_magic() {
        assert_eq!(
            classify_content_sample(b"%PDF-1.7\n1 0 obj", true),
            FileContentClassification::binary(FileContentClassificationSource::Signature)
        );
        assert_eq!(
            classify_content_sample(b"BLENDER-v300", true).kind,
            FileContentKind::Binary
        );
    }

    #[test]
    fn classifies_nul_and_dense_controls_as_binary() {
        assert_eq!(
            classify_content_sample(b"plain\0payload", true).kind,
            FileContentKind::Binary
        );
        assert_eq!(
            classify_content_sample(&[1, 2, 3, 4, b'a'], true).source,
            FileContentClassificationSource::ControlBytes
        );
    }

    #[test]
    fn classifies_legacy_encoded_text_with_detected_encoding() {
        let source = "// \u{D55C}\u{AE00} \u{C804}\u{CCB4} \u{C8FC}\u{C11D}\n// \u{C774} \u{D30C}\u{C77C}\u{C740} \u{D14C}\u{C2A4}\u{D2B8} \u{D30C}\u{C77C}\u{C785}\u{B2C8}\u{B2E4}.\n";
        let (encoded, _, had_errors) = encoding_rs::EUC_KR.encode(source);
        assert!(!had_errors);
        let classification = classify_content_sample(&encoded, true);
        assert_eq!(classification.kind, FileContentKind::Text);
        assert_eq!(
            classification.source,
            FileContentClassificationSource::LegacyEncoding
        );
        assert_eq!(classification.encoding, Some("EUC-KR"));

        let western = classify_content_sample(b"caf\xe9 \x97 na\xefve\n", true);
        assert_eq!(western.kind, FileContentKind::Text);
        assert_eq!(
            western.source,
            FileContentClassificationSource::LegacyEncoding
        );
        assert_eq!(western.encoding, Some("windows-1252"));
    }

    #[test]
    fn classifies_control_heavy_invalid_bytes_unknown_or_binary() {
        let classification = classify_content_sample(&[0x81, 0x8d, 0x8f, 0x90, 0x9d], true);
        assert_ne!(classification.kind, FileContentKind::Binary);
        assert_ne!(
            classification.source,
            FileContentClassificationSource::Deferred
        );
    }

    #[test]
    fn accepts_utf8_codepoint_truncated_only_by_sampling_boundary() {
        assert_eq!(
            classify_content_sample(&[b'a', b'b', 0xe4, b'\xb8'], false).kind,
            FileContentKind::Text
        );
        assert_eq!(
            classify_content_sample(&[b'a', b'b', 0xe4, b'\xb8'], true).kind,
            FileContentKind::Text
        );
    }
}

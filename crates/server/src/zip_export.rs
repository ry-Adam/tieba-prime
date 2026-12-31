//! Round 8 纯 Rust 零新依赖 STORED（method=0）ZIP 打包器（仅复用已在 Cargo.lock 中的 `crc32fast`）。
//! 严格拒绝任何路径穿越 / Zip Slip 风险条目名。

use anyhow::{Result, bail};

const LOCAL_FILE_HEADER_SIG: u32 = 0x0403_4b50;
const CENTRAL_DIR_HEADER_SIG: u32 = 0x0201_4b50;
const END_OF_CENTRAL_DIR_SIG: u32 = 0x0605_4b50;
const UTF8_FLAG: u16 = 0x0800;

#[derive(Debug, Clone)]
struct ZipEntryMeta {
    name: Vec<u8>,
    crc32: u32,
    size: u32,
    local_header_offset: u32,
}

/// 校验 ZIP 条目相对路径安全性（仅允许平铺安全路径，禁 `..`、前导 `/`、`\\`、空字节与控制字符）。
pub fn validate_zip_entry_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        bail!("压缩包条目名不能为空");
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') || trimmed.contains(':') {
        bail!("压缩包条目名不允许绝对路径或盘符：{trimmed}");
    }
    if trimmed.contains('\\') || trimmed.chars().any(|c| c.is_control()) {
        bail!("压缩包条目名包含非法字符");
    }
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            bail!("压缩包条目名不允许相对跳转：{trimmed}");
        }
    }
    Ok(trimmed.to_string())
}

/// 轻量 STORED（无压缩）ZIP 写入器：图片格式（JPEG/PNG/WEBP/GIF）本身已高度压缩，
/// 使用 method=0 可零 CPU 损耗、零额外 C/外部依赖输出标准兼容压缩包。
#[derive(Default)]
pub struct StoredZipWriter {
    buf: Vec<u8>,
    entries: Vec<ZipEntryMeta>,
}

impl StoredZipWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_file(&mut self, entry_name: &str, data: &[u8]) -> Result<()> {
        let safe_name = validate_zip_entry_name(entry_name)?;
        let size = u32::try_from(data.len()).map_err(|_| anyhow::anyhow!("单个文件超过压缩包上限"))?;
        let offset = u32::try_from(self.buf.len()).map_err(|_| anyhow::anyhow!("压缩包总大小超限"))?;
        let name_bytes = safe_name.into_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| anyhow::anyhow!("压缩包条目名过长"))?;

        let mut hasher = crc32fast::Hasher::new();
        hasher.update(data);
        let crc = hasher.finalize();

        // Local File Header (30 bytes + name)
        self.buf.extend_from_slice(&LOCAL_FILE_HEADER_SIG.to_le_bytes());
        self.buf.extend_from_slice(&20u16.to_le_bytes()); // version needed (2.0)
        self.buf.extend_from_slice(&UTF8_FLAG.to_le_bytes()); // general purpose bit flag
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // compression method: STORED (0)
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
        self.buf.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date (fixed valid DOS date)
        self.buf.extend_from_slice(&crc.to_le_bytes());
        self.buf.extend_from_slice(&size.to_le_bytes()); // compressed size
        self.buf.extend_from_slice(&size.to_le_bytes()); // uncompressed size
        self.buf.extend_from_slice(&name_len.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra field len
        self.buf.extend_from_slice(&name_bytes);
        self.buf.extend_from_slice(data);

        self.entries.push(ZipEntryMeta {
            name: name_bytes,
            crc32: crc,
            size,
            local_header_offset: offset,
        });
        Ok(())
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn finish(mut self) -> Result<Vec<u8>> {
        let cd_offset = u32::try_from(self.buf.len())
            .map_err(|_| anyhow::anyhow!("压缩包目录偏移超限"))?;
        let count = u16::try_from(self.entries.len())
            .map_err(|_| anyhow::anyhow!("压缩包条目数超限"))?;

        for entry in &self.entries {
            let name_len = u16::try_from(entry.name.len())
                .map_err(|_| anyhow::anyhow!("压缩包条目名过长"))?;
            self.buf.extend_from_slice(&CENTRAL_DIR_HEADER_SIG.to_le_bytes());
            self.buf.extend_from_slice(&20u16.to_le_bytes()); // version made by
            self.buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
            self.buf.extend_from_slice(&UTF8_FLAG.to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // method: STORED
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
            self.buf.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
            self.buf.extend_from_slice(&entry.crc32.to_le_bytes());
            self.buf.extend_from_slice(&entry.size.to_le_bytes());
            self.buf.extend_from_slice(&entry.size.to_le_bytes());
            self.buf.extend_from_slice(&name_len.to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // comment len
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // disk number
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            self.buf.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            self.buf.extend_from_slice(&entry.local_header_offset.to_le_bytes());
            self.buf.extend_from_slice(&entry.name);
        }

        let cd_size = u32::try_from(self.buf.len())
            .map_err(|_| anyhow::anyhow!("压缩包目录大小超限"))?
            .saturating_sub(cd_offset);

        // End of Central Directory Record (22 bytes)
        self.buf.extend_from_slice(&END_OF_CENTRAL_DIR_SIG.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // disk number
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
        self.buf.extend_from_slice(&count.to_le_bytes());
        self.buf.extend_from_slice(&count.to_le_bytes());
        self.buf.extend_from_slice(&cd_size.to_le_bytes());
        self.buf.extend_from_slice(&cd_offset.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // comment len

        Ok(self.buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_zip_writer_produces_valid_structure_and_crc32() {
        let mut w = StoredZipWriter::new();
        let p1 = b"\x89PNG\r\n\x1a\nhello";
        let p2 = b"\xff\xd8\xff\xe0world";
        w.add_file("images/0001_f1.png", p1).unwrap();
        w.add_file("images/0002_f2.jpg", p2).unwrap();
        let bytes = w.finish().unwrap();
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        let eocd_pos = bytes.len() - 22;
        assert_eq!(&bytes[eocd_pos..eocd_pos + 4], b"PK\x05\x06");
        let total = u16::from_le_bytes([bytes[eocd_pos + 10], bytes[eocd_pos + 11]]);
        assert_eq!(total, 2);
        let stored_crc1 = u32::from_le_bytes(bytes[14..18].try_into().unwrap());
        let expected_crc1 = crc32fast::hash(p1);
        assert_eq!(stored_crc1, expected_crc1);
    }

    #[test]
    fn zip_entry_validation_blocks_zip_slip() {
        assert!(validate_zip_entry_name("images/0001_f1.jpg").is_ok());
        for bad in [
            "",
            "../evil.png",
            "images/../../evil.png",
            "/etc/passwd",
            "images\\evil.png",
            "C:\\evil.png",
            "images/./evil.png",
            "images/evil\n.png",
        ] {
            assert!(
                validate_zip_entry_name(bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }
}

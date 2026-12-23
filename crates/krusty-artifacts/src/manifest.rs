//! The unchanged v3 manifest grammar for files in a compiler artifact publication.
//!
//! The manifest lists target-relative paths and plain content digests. Filesystem stores and
//! downloaded consumers validate the same wire record with their own byte source.

use crate::digest::{Digest, Hasher};

pub const STORE_FORMAT_VERSION: u32 = 3;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileRecord {
    pub path: String,
    pub length: usize,
    pub content: Digest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Manifest {
    pub abi: Digest,
    pub files: Vec<FileRecord>,
}

impl Manifest {
    /// Line-oriented and hand-written: the crate takes no serialization dependency, and a format a
    /// human can read in a cache directory is worth more here than a compact one.
    pub fn render(&self) -> String {
        let mut out = format!(
            "version {STORE_FORMAT_VERSION}\nabi {}\ncount {}\n",
            self.abi,
            self.files.len()
        );
        for record in &self.files {
            out.push_str(&format!(
                "file {} {} {}\n",
                record.length, record.content, record.path
            ));
        }
        out.push_str(&format!("integrity {}\nend\n", self.integrity()));
        out
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let version = lines.next()?.strip_prefix("version ")?;
        if version.trim() != STORE_FORMAT_VERSION.to_string() {
            return None;
        }
        let abi = Digest::parse_hex(lines.next()?.strip_prefix("abi ")?.trim())?;
        let count: usize = lines.next()?.strip_prefix("count ")?.trim().parse().ok()?;
        // Each record occupies at least one byte in the original text.
        if count > text.len() {
            return None;
        }
        let mut files = Vec::with_capacity(count);
        for _ in 0..count {
            let line = lines.next()?;
            let rest = line.strip_prefix("file ")?;
            // `length content path`, where path may itself contain spaces.
            let (length, rest) = rest.split_once(' ')?;
            let (content, path) = rest.split_once(' ')?;
            files.push(FileRecord {
                path: path.to_string(),
                length: length.parse().ok()?,
                content: Digest::parse_hex(content)?,
            });
        }
        let integrity = Digest::parse_hex(lines.next()?.strip_prefix("integrity ")?.trim())?;
        if lines.next()? != "end" || lines.next().is_some() {
            return None;
        }
        let manifest = Self { abi, files };
        (manifest.integrity() == integrity).then_some(manifest)
    }

    pub fn integrity(&self) -> Digest {
        let mut hasher = Hasher::new();
        hasher.nested("abi", self.abi);
        hasher.count("files", self.files.len());
        for record in &self.files {
            hasher.text("path", &record.path);
            hasher.field("length", &(record.length as u64).to_le_bytes());
            hasher.nested("content", record.content);
        }
        hasher.finish()
    }
}

/// The exact existing build-layer ABI fingerprint for an artifact whose entire output is its
/// dependency contract. The file records already carry the full content hashes.
pub fn whole_output_abi<T>(
    reason: &str,
    files: &[T],
    path: impl Fn(&T) -> &str,
    content: impl Fn(&T) -> Digest,
) -> Digest {
    let mut hasher = Hasher::new();
    hasher.text("abi-kind", "whole-output");
    hasher.text("reason", reason);
    let mut ordered = files.iter().collect::<Vec<_>>();
    ordered.sort_by(|a, b| path(a).cmp(path(b)));
    hasher.count("artifacts", ordered.len());
    for record in ordered {
        hasher.text("path", path(record));
        hasher.nested("content", content(record));
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::digest::digest_bytes;

    #[test]
    fn manifest_v3_roundtrip_and_malformed_records() {
        let files = vec![FileRecord {
            path: "library body image.bin".into(),
            length: 3,
            content: digest_bytes(b"abc"),
        }];
        let manifest = Manifest {
            abi: whole_output_abi(
                "body facts",
                &files,
                |record| &record.path,
                |record| record.content,
            ),
            files,
        };
        let text = manifest.render();
        assert_eq!(text, format!("version 3\nabi {}\ncount 1\nfile 3 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad library body image.bin\nintegrity {}\nend\n", manifest.abi, manifest.integrity()));
        assert_eq!(Manifest::parse(&text), Some(manifest));
        for malformed in [
            text.replace("version 3", "version 2"),
            text.replace("count 1", "count 999999999"),
            text.replace("file 3", "file 4"),
            text.replace("image.bin", "other.bin"),
            text.replace("end\n", ""),
            format!("{text}extra"),
        ] {
            assert_eq!(Manifest::parse(&malformed), None);
        }
    }
}

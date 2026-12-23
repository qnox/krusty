//! Content digests, and an injective encoding to feed them.
//!
//! Everything in this crate that protects against shipping a wrong binary — cache keys, file
//! identity, ABI fingerprints, artifact integrity — reduces to a digest. Two properties are
//! required of that reduction, and FNV-1a-over-a-formatted-string had neither.
//!
//! # 1. The digest must be collision-resistant
//!
//! A 64-bit non-cryptographic hash is trivially collided on purpose and meets birthday collisions
//! by accident at ~2^32 entries. For a value whose only job is to decide "are these two compilations
//! the same", that is the wrong tool: a collision is a stale cache hit, which is a wrong binary with
//! no diagnostic. SHA-256 is implemented here rather than taken as a dependency, in the same spirit
//! as the hand-written class-file writer and LRU — the algorithm is fully specified (FIPS 180-4),
//! it is ~100 lines, and it is checked against the standard vectors below.
//!
//! # 2. The encoding must be injective
//!
//! Hashing a rendered string is only sound if distinct inputs cannot render identically. The
//! previous `format!`-and-newline-join encoding was not injective: one compiler flag containing a
//! newline rendered exactly like two flags, and the same held for paths, environment values and
//! plugin options. Two genuinely different compilations could therefore share a key.
//!
//! [`Hasher::field`] fixes that by length-delimiting every value it absorbs: each field contributes
//! its tag length, tag bytes, value length and value bytes. No value's content can be mistaken for
//! a delimiter, because delimiters are lengths rather than characters.

use std::fmt;

#[cfg(feature = "file-digests")]
mod lanes;

/// A 256-bit content digest.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Digest([u8; 32]);

impl Digest {
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Parse the 64-character lowercase hex form produced by [`fmt::Display`].
    pub fn parse_hex(text: &str) -> Option<Self> {
        if text.len() != 64 {
            return None;
        }
        let mut bytes = [0u8; 32];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok()?;
        }
        Some(Self(bytes))
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Digest({self})")
    }
}

/// Absorbs length-delimited fields and produces a [`Digest`].
#[derive(Clone, Default)]
pub struct Hasher {
    state: Sha256,
}

impl Hasher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Absorb one tagged field. The tag names what the value is, so two fields carrying the same
    /// bytes under different meanings cannot collide either.
    pub fn field(&mut self, tag: &str, value: &[u8]) -> &mut Self {
        self.state.update(&(tag.len() as u64).to_le_bytes());
        self.state.update(tag.as_bytes());
        self.state.update(&(value.len() as u64).to_le_bytes());
        self.state.update(value);
        self
    }

    pub fn text(&mut self, tag: &str, value: &str) -> &mut Self {
        self.field(tag, value.as_bytes())
    }

    /// Absorb a count, so a list's length is part of its identity rather than implied by its
    /// elements. Without this, one list of two items and two adjacent lists of one could agree.
    pub fn count(&mut self, tag: &str, value: usize) -> &mut Self {
        self.field(tag, &(value as u64).to_le_bytes())
    }

    /// Absorb another digest as a field — how a dependency's ABI enters a dependent's key.
    pub fn nested(&mut self, tag: &str, value: Digest) -> &mut Self {
        self.field(tag, value.as_bytes())
    }

    pub fn finish(&self) -> Digest {
        Digest(self.state.clone().finalize())
    }
}

/// A [`fmt::Write`] sink that feeds a plain SHA-256, so a value's rendering is digested as it is
/// produced instead of being collected into a `String` first. Its digest equals [`digest_bytes`] of
/// the same rendering.
#[derive(Default)]
pub struct DigestWriter {
    state: Sha256,
}

impl DigestWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn finish(self) -> Digest {
        Digest(self.state.finalize())
    }
}

impl fmt::Write for DigestWriter {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.state.update(text.as_bytes());
        Ok(())
    }
}

/// Digest of how `value` renders under [`fmt::Debug`], without materializing the rendering.
pub fn digest_debug(value: &impl fmt::Debug) -> Digest {
    use fmt::Write;
    let mut writer = DigestWriter::new();
    write!(writer, "{value:?}").expect("a digest sink never fails");
    writer.finish()
}

/// Convenience: digest a byte slice directly.
pub fn digest_bytes(bytes: &[u8]) -> Digest {
    let mut state = Sha256::default();
    state.update(bytes);
    Digest(state.finalize())
}

/// The size of the pieces [`digest_file`] digests independently.
#[cfg(feature = "file-digests")]
const FILE_CHUNK: u64 = 1 << 20;

/// The bytes one task of [`digest_files`] reads: [`lanes::LANES`] consecutive pieces.
#[cfg(feature = "file-digests")]
const GROUP: u64 = lanes::LANES as u64 * FILE_CHUNK;

/// Digest a file's contents: its length and the SHA-256 of each consecutive [`FILE_CHUNK`]-sized
/// piece, absorbed in order. Up to [`lanes::LANES`] pieces are digested at once on the vector
/// unit, and no file is ever held whole. Every byte still enters the digest; only the way the
/// bytes are grouped differs from a plain SHA-256 of the file.
#[cfg(feature = "file-digests")]
pub fn digest_file(path: &std::path::Path) -> std::io::Result<Digest> {
    digest_files(&[path], 1).pop().expect("one digest per file")
}

/// [`digest_file`] of every path, in order, on `workers` threads in total. The pieces of all files
/// form one queue, so a single large file (a JDK image) is spread over the workers as readily as
/// many small ones, and no more than `workers` threads and buffers ever exist.
#[cfg(feature = "file-digests")]
pub fn digest_files(paths: &[&std::path::Path], workers: usize) -> Vec<std::io::Result<Digest>> {
    let opened: Vec<std::io::Result<(std::fs::File, u64)>> = paths
        .iter()
        .map(|path| {
            let file = std::fs::File::open(path)?;
            let length = file.metadata()?.len();
            Ok((file, length))
        })
        .collect();
    // A task is one group of one file; an empty file is one empty group.
    let tasks: Vec<(usize, u64)> = opened
        .iter()
        .enumerate()
        .filter_map(|(index, file)| file.as_ref().ok().map(|(_, length)| (index, *length)))
        .flat_map(|(index, length)| {
            (0..length.div_ceil(GROUP).max(1)).map(move |group| (index, group))
        })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let worker = || {
        let mut done = Vec::new();
        let mut buffer = Vec::new();
        while let Some(&(index, group)) =
            tasks.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
        {
            let (file, length) = opened[index]
                .as_ref()
                .expect("only opened files have tasks");
            done.push((
                index,
                group,
                group_digests(file, *length, group, &mut buffer),
            ));
        }
        done
    };
    let workers = workers.clamp(1, tasks.len().max(1));
    let mut done: Vec<_> = if workers == 1 {
        worker()
    } else {
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers).map(|_| scope.spawn(worker)).collect();
            handles
                .into_iter()
                .flat_map(|handle| handle.join().expect("a digest worker panicked"))
                .collect()
        })
    };
    done.sort_by_key(|(index, group, _)| (*index, *group));
    let mut done = done.into_iter().peekable();
    opened
        .into_iter()
        .enumerate()
        .map(|(index, file)| {
            let (_, length) = file?;
            let mut hasher = Hasher::new();
            hasher.field("length", &length.to_le_bytes());
            hasher.count("chunks", length.div_ceil(FILE_CHUNK).max(1) as usize);
            let mut failure = None;
            while let Some((_, _, digests)) = done.next_if(|(task, _, _)| *task == index) {
                match digests {
                    Ok(digests) => digests.into_iter().for_each(|digest| {
                        hasher.nested("chunk", digest);
                    }),
                    Err(error) => failure = failure.or(Some(error)),
                }
            }
            match failure {
                Some(error) => Err(error),
                None => Ok(hasher.finish()),
            }
        })
        .collect()
}

/// The digests of the pieces in group `group` of a file of `length` bytes.
#[cfg(feature = "file-digests")]
fn group_digests(
    file: &std::fs::File,
    length: u64,
    group: u64,
    buffer: &mut Vec<u8>,
) -> std::io::Result<Vec<Digest>> {
    let start = group * GROUP;
    let size = (length - start.min(length)).min(GROUP) as usize;
    buffer.resize(size, 0);
    read_exact_at(file, buffer, start)?;
    Ok(piece_digests(buffer))
}

/// The digest of each consecutive [`FILE_CHUNK`]-sized piece of `bytes`; one piece when empty.
#[cfg(feature = "file-digests")]
fn piece_digests(bytes: &[u8]) -> Vec<Digest> {
    let chunk = FILE_CHUNK as usize;
    let full = bytes.len() / chunk * chunk;
    let mut digests = Vec::new();
    if full > 0 {
        let pieces: Vec<&[u8]> = bytes[..full].chunks(chunk).collect();
        digests.extend(lanes::digest_equal(&pieces).into_iter().map(Digest));
    }
    if full < bytes.len() || bytes.is_empty() {
        digests.push(digest_bytes(&bytes[full..]));
    }
    digests
}

/// [`digest_file`] of a file whose contents are `bytes`, already read: a reader that parses what
/// it digests holds one snapshot of the file, never a second read of its path.
#[cfg(feature = "file-digests")]
pub fn digest_contents(bytes: &[u8]) -> Digest {
    let length = bytes.len() as u64;
    let mut hasher = Hasher::new();
    hasher.field("length", &length.to_le_bytes());
    hasher.count("chunks", length.div_ceil(FILE_CHUNK).max(1) as usize);
    for group in bytes.chunks(GROUP as usize) {
        for digest in piece_digests(group) {
            hasher.nested("chunk", digest);
        }
    }
    if bytes.is_empty() {
        for digest in piece_digests(bytes) {
            hasher.nested("chunk", digest);
        }
    }
    hasher.finish()
}

#[cfg(all(feature = "file-digests", unix))]
fn read_exact_at(file: &std::fs::File, buffer: &mut [u8], offset: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buffer, offset)
}

#[cfg(all(feature = "file-digests", windows))]
fn read_exact_at(
    file: &std::fs::File,
    mut buffer: &mut [u8],
    mut offset: u64,
) -> std::io::Result<()> {
    while !buffer.is_empty() {
        match std::os::windows::fs::FileExt::seek_read(file, buffer, offset)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            read => {
                buffer = &mut buffer[read..];
                offset += read as u64;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// SHA-256 (FIPS 180-4). Straightforward reference implementation; correctness is pinned by the
// standard test vectors in this module's tests.
// ---------------------------------------------------------------------------------------------

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const IV: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

#[derive(Clone)]
struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffered: usize,
    length: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self {
            state: IV,
            buffer: [0; 64],
            buffered: 0,
            length: 0,
        }
    }
}

impl Sha256 {
    fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        if self.buffered > 0 {
            let take = (64 - self.buffered).min(data.len());
            self.buffer[self.buffered..self.buffered + take].copy_from_slice(&data[..take]);
            self.buffered += take;
            data = &data[take..];
            if self.buffered == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffered = 0;
            }
        }
        while data.len() >= 64 {
            let (block, rest) = data.split_at(64);
            let mut fixed = [0u8; 64];
            fixed.copy_from_slice(block);
            self.compress(&fixed);
            data = rest;
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffered = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_length = self.length.wrapping_mul(8);
        self.update(&[0x80]);
        // `update` advanced `length`; padding length is derived from the buffered count instead.
        while self.buffered != 56 {
            self.update(&[0x00]);
        }
        let mut block = self.buffer;
        block[56..].copy_from_slice(&bit_length.to_be_bytes());
        self.compress(&block);

        let mut out = [0u8; 32];
        for (index, word) in self.state.iter().enumerate() {
            out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (index, word) in w.iter_mut().enumerate().take(16) {
            let start = index * 4;
            *word = u32::from_be_bytes([
                block[start],
                block[start + 1],
                block[start + 2],
                block[start + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = w[index - 15].rotate_right(7)
                ^ w[index - 15].rotate_right(18)
                ^ (w[index - 15] >> 3);
            let s1 = w[index - 2].rotate_right(17)
                ^ w[index - 2].rotate_right(19)
                ^ (w[index - 2] >> 10);
            w[index] = w[index - 16]
                .wrapping_add(s0)
                .wrapping_add(w[index - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[index])
                .wrapping_add(w[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rendering digested as it is written equals the digest of the rendered bytes, across the
    /// block boundary, so a streamed view keeps every existing cache key.
    #[test]
    fn streamed_debug_digests_as_its_rendering() {
        for length in [0usize, 1, 55, 56, 63, 64, 65, 1000] {
            let value = (0..length).map(|index| index as u32).collect::<Vec<_>>();
            assert_eq!(
                digest_debug(&value),
                digest_bytes(format!("{value:?}").as_bytes()),
                "length {length}"
            );
        }
    }

    /// Contents already read digest as the file holding them does, across the piece and group
    /// boundaries.
    #[cfg(feature = "file-digests")]
    #[test]
    fn contents_digest_as_their_file() {
        let dir =
            std::env::temp_dir().join(format!("krusty-digest-contents-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the scratch directory");
        let chunk = FILE_CHUNK as usize;
        let group = GROUP as usize;
        for length in [0, 1, chunk, chunk + 3, group, group + chunk + 5] {
            let bytes = (0..length).map(|at| (at % 251) as u8).collect::<Vec<_>>();
            let path = dir.join(format!("{length}.bin"));
            std::fs::write(&path, &bytes).expect("write the file");
            assert_eq!(
                digest_contents(&bytes),
                digest_file(&path).expect("digest the file"),
                "{length} bytes"
            );
        }
        std::fs::remove_dir_all(&dir).expect("remove the scratch directory");
    }

    /// FIPS 180-4 / NIST standard vectors. These pin the implementation; if it is ever replaced by
    /// a dependency, these keep the replacement honest.
    #[test]
    fn matches_the_standard_sha256_vectors() {
        for (input, expected) in [
            (
                "",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                "abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
        ] {
            assert_eq!(
                digest_bytes(input.as_bytes()).to_string(),
                expected,
                "SHA-256 of {input:?}"
            );
        }
    }

    /// A multi-block message exercises the buffering path across `update` boundaries.
    #[test]
    fn a_long_message_hashes_across_block_boundaries() {
        let million_a = vec![b'a'; 1_000_000];
        assert_eq!(
            digest_bytes(&million_a).to_string(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn chunked_updates_agree_with_one_shot() {
        let data: Vec<u8> = (0..500u32).map(|n| (n % 251) as u8).collect();
        let one_shot = digest_bytes(&data);
        let mut chunked = Sha256::default();
        for chunk in data.chunks(7) {
            chunked.update(chunk);
        }
        assert_eq!(Digest(chunked.finalize()), one_shot);
    }

    #[test]
    fn hex_round_trips() {
        let digest = digest_bytes(b"round trip");
        assert_eq!(Digest::parse_hex(&digest.to_string()), Some(digest));
        assert_eq!(Digest::parse_hex("short"), None);
        assert_eq!(Digest::parse_hex(&"z".repeat(64)), None);
    }

    /// The property the previous encoding lacked: a value containing the old delimiter cannot
    /// impersonate two values.
    #[test]
    fn field_encoding_is_injective_across_delimiters() {
        let mut one_flag = Hasher::new();
        one_flag.count("flags", 1).text("flag", "-a\n-b");

        let mut two_flags = Hasher::new();
        two_flags
            .count("flags", 2)
            .text("flag", "-a")
            .text("flag", "-b");

        assert_ne!(
            one_flag.finish(),
            two_flags.finish(),
            "one flag containing a newline must not hash like two flags"
        );
    }

    #[test]
    fn field_tags_separate_identical_values() {
        let mut as_source = Hasher::new();
        as_source.text("source", "same-bytes");
        let mut as_classpath = Hasher::new();
        as_classpath.text("classpath", "same-bytes");
        assert_ne!(
            as_source.finish(),
            as_classpath.finish(),
            "the same bytes under different meanings must not collide"
        );
    }

    #[test]
    fn list_length_participates() {
        let mut empty = Hasher::new();
        empty.count("items", 0);
        let mut one_empty_item = Hasher::new();
        one_empty_item.count("items", 1).text("item", "");
        assert_ne!(empty.finish(), one_empty_item.finish());
    }

    #[test]
    fn identical_field_sequences_agree() {
        let build = || {
            let mut h = Hasher::new();
            h.text("compiler", "krusty-1").count("sources", 2);
            h.text("source", "a.kt").text("source", "b.kt");
            h.finish()
        };
        assert_eq!(build(), build());
    }

    /// Every byte of a file spanning several chunks enters its digest, the last chunk's included.
    #[cfg(feature = "file-digests")]
    #[test]
    fn a_file_digest_covers_every_chunk() {
        let path = std::env::temp_dir().join(format!("krusty-digest-file-{}", std::process::id()));
        let chunk = super::FILE_CHUNK as usize;
        // More pieces than one pass digests at once, and a partial last piece.
        let mut contents = vec![7u8; (super::lanes::LANES + 1) * chunk + 1];
        let digest = |contents: &[u8]| {
            std::fs::write(&path, contents).expect("write the file");
            super::digest_file(&path).expect("digest the file")
        };
        let base = digest(&contents);
        assert_eq!(digest(&contents), base);
        for index in [0, chunk, super::lanes::LANES * chunk, contents.len() - 1] {
            contents[index] ^= 1;
            assert_ne!(digest(&contents), base, "byte {index}");
            contents[index] ^= 1;
        }
        contents.push(7);
        assert_ne!(digest(&contents), base, "an appended byte");
        assert_ne!(digest(&[]), digest(&[0]), "an empty file");
        let _ = std::fs::remove_file(&path);
    }

    /// Digesting files together on several workers gives each file its own [`super::digest_file`],
    /// and a file that cannot be read fails alone.
    #[cfg(feature = "file-digests")]
    #[test]
    fn files_digested_together_keep_their_own_digests() {
        let directory =
            std::env::temp_dir().join(format!("krusty-digest-files-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("create the directory");
        let chunk = super::FILE_CHUNK as usize;
        let sizes = [0, 1, chunk, 3 * super::lanes::LANES * chunk + 5, 17];
        let paths: Vec<_> = sizes
            .iter()
            .enumerate()
            .map(|(index, size)| {
                let path = directory.join(format!("file-{index}"));
                let contents: Vec<u8> = (0..*size).map(|byte| (byte * 13 + index) as u8).collect();
                std::fs::write(&path, contents).expect("write a file");
                path
            })
            .collect();
        let missing = directory.join("missing");
        let mut all: Vec<&std::path::Path> = paths.iter().map(|path| path.as_path()).collect();
        all.insert(2, &missing);
        let together = super::digest_files(&all, 3);
        assert_eq!(together.len(), all.len());
        for (path, digest) in all.iter().zip(together) {
            match super::digest_file(path) {
                Ok(alone) => assert_eq!(digest.expect("readable"), alone, "{}", path.display()),
                Err(_) => assert!(digest.is_err(), "{}", path.display()),
            }
        }
        let _ = std::fs::remove_dir_all(&directory);
    }
}

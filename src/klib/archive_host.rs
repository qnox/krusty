//! The host operations a KLIB container read depends on and that an embedding build may do
//! faster than this crate: inflating a deflated entry and digesting bytes with SHA-256.
//!
//! The container reader stays synchronous. A build whose platform offers these natively (a
//! browser has `DecompressionStream` and SubtleCrypto) installs its own implementation once,
//! before the first archive opens; every other build uses [`NativeArchiveHost`]. The choice
//! belongs to the build, never to how an archive reaches the compiler.

use std::io::{self, Read};
use std::sync::OnceLock;

/// What the embedding build provides to the KLIB container reader.
pub trait ArchiveHost: Send + Sync {
    /// The bytes a raw-deflate stream (a zip entry's stored data) inflates to. `size` is the
    /// uncompressed length the zip directory records.
    fn inflate(&self, deflated: &[u8], size: usize) -> io::Result<Vec<u8>>;

    /// The SHA-256 digest of `bytes`.
    fn sha256(&self, bytes: &[u8]) -> [u8; 32];

    /// [`Self::sha256`] for several inputs, answered in order. A host whose hash is asynchronous
    /// overrides this to run them concurrently and suspend once.
    fn sha256_many(&self, inputs: &[&[u8]]) -> Vec<[u8; 32]> {
        inputs.iter().map(|bytes| self.sha256(bytes)).collect()
    }
}

/// The portable implementation: `flate2` and `sha2`.
pub struct NativeArchiveHost;

impl ArchiveHost for NativeArchiveHost {
    fn inflate(&self, deflated: &[u8], size: usize) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(size);
        // One byte past the declared size is enough for the caller to see a size mismatch.
        flate2::read::DeflateDecoder::new(deflated)
            .take(size as u64 + 1)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn sha256(&self, bytes: &[u8]) -> [u8; 32] {
        use sha2::{Digest as _, Sha256};
        Sha256::digest(bytes).into()
    }
}

static HOST: OnceLock<&'static dyn ArchiveHost> = OnceLock::new();

/// Install the build's implementation. It must run before the first archive is read: once any
/// archive has used the host, or another one is installed, this returns the refused host.
pub fn install_archive_host(
    host: &'static dyn ArchiveHost,
) -> Result<(), &'static dyn ArchiveHost> {
    HOST.set(host)
}

/// The installed host, or [`NativeArchiveHost`]; reading it fixes the choice for the process.
pub(super) fn archive_host() -> &'static dyn ArchiveHost {
    *HOST.get_or_init(|| &NativeArchiveHost)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_native_host_inflates_raw_deflate_and_digests_sha256() {
        // "abc" stored as one final fixed-Huffman block.
        let deflated = [0x4b, 0x4c, 0x4a, 0x06, 0x00];
        assert_eq!(
            NativeArchiveHost.inflate(&deflated, 3).expect("inflate"),
            b"abc"
        );
        assert!(NativeArchiveHost.inflate(&[0xff, 0xff], 3).is_err());
        assert_eq!(
            NativeArchiveHost
                .inflate(&deflated, 1)
                .expect("inflate")
                .len(),
            2,
            "a stream longer than its declared size stops one byte past it"
        );
        let digest = NativeArchiveHost.sha256(b"abc");
        assert_eq!(
            digest[..4],
            [0xba, 0x78, 0x16, 0xbf],
            "SHA-256(\"abc\") begins ba7816bf"
        );
    }
}

//! The browser's implementation of the compiler's archive host: SHA-256 is SubtleCrypto's, called
//! from Rust through an import the page marks as JSPI suspending.
//!
//! SubtleCrypto is asynchronous and the compiler core is synchronous, so a call suspends the
//! WebAssembly stack until its promise settles. That only works inside an export the page wrapped
//! with `WebAssembly.promising`, which is why opening the libraries is a raw export
//! ([`crate::krusty_open`]) rather than a `wasm_bindgen` method. The compiler digests an archive's
//! entries in one request (`sha256_many`), so the page runs them concurrently and the stack
//! suspends once per archive.
//!
//! Inflating stays in `flate2`: `DecompressionStream("deflate-raw")` was measured, one request per
//! entry and one per archive, and neither beat it (see the pull request).

use std::io;

use krusty::klib::archive_host::{ArchiveHost, NativeArchiveHost};

#[link(wasm_import_module = "./archive-host.mjs")]
extern "C" {
    /// Digest `count` inputs. `jobs` holds three `u32`s per input: the address and length of the
    /// bytes, then the address of the 32 bytes that receive the SHA-256 digest.
    fn sha256_many(count: usize, jobs: *const u32);
}

pub(crate) struct BrowserArchiveHost;

impl ArchiveHost for BrowserArchiveHost {
    fn inflate(&self, deflated: &[u8], size: usize) -> io::Result<Vec<u8>> {
        NativeArchiveHost.inflate(deflated, size)
    }

    fn sha256(&self, bytes: &[u8]) -> [u8; 32] {
        self.sha256_many(&[bytes])[0]
    }

    fn sha256_many(&self, inputs: &[&[u8]]) -> Vec<[u8; 32]> {
        let mut digests = vec![[0u8; 32]; inputs.len()];
        let jobs = inputs
            .iter()
            .zip(&mut digests)
            .flat_map(|(bytes, digest)| {
                [
                    bytes.as_ptr() as u32,
                    bytes.len() as u32,
                    digest.as_mut_ptr() as u32,
                ]
            })
            .collect::<Vec<_>>();
        // SAFETY: every address names a live buffer of the stated length for the call, and the
        // host writes exactly 32 bytes to each digest address.
        unsafe { sha256_many(inputs.len(), jobs.as_ptr()) };
        digests
    }
}

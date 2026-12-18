//! The browser's implementation of the compiler's archive host: SHA-256 is SubtleCrypto's, called
//! from Rust through an import the page marks as JSPI suspending.
//!
//! SubtleCrypto is asynchronous and the compiler core is synchronous, so a call suspends the
//! WebAssembly stack until its promise settles. That only works inside an export the page wrapped
//! with `WebAssembly.promising`, which is why opening the libraries is a raw export
//! ([`crate::krusty_open`]) rather than a `wasm_bindgen` method. The compiler digests each archive
//! as one buffer, so the stack suspends once per archive.
//!
//! Inflating stays in `flate2`: `DecompressionStream("deflate-raw")` was measured, one request per
//! entry and one per archive, and neither beat it (see the pull request).

use std::io;

use krusty::klib::archive_host::{ArchiveHost, NativeArchiveHost};

#[link(wasm_import_module = "./archive-host.mjs")]
extern "C" {
    /// Digest the `len` bytes at `bytes` with SHA-256 into the 32 bytes at `digest`.
    fn sha256(bytes: *const u8, len: usize, digest: *mut u8);
}

pub(crate) struct BrowserArchiveHost;

impl ArchiveHost for BrowserArchiveHost {
    fn inflate(&self, deflated: &[u8], size: usize) -> io::Result<Vec<u8>> {
        NativeArchiveHost.inflate(deflated, size)
    }

    fn sha256(&self, bytes: &[u8]) -> [u8; 32] {
        let mut digest = [0u8; 32];
        // SAFETY: `bytes` and `digest` are live buffers of the stated lengths for the call, and
        // the host writes exactly 32 bytes to `digest`.
        unsafe { sha256(bytes.as_ptr(), bytes.len(), digest.as_mut_ptr()) };
        digest
    }
}

//! The browser's implementation of the compiler's archive host: SHA-256 is SubtleCrypto's, called
//! from Rust through an import the page marks as JSPI suspending.
//!
//! SubtleCrypto is asynchronous and the compiler core is synchronous, so each digest suspends the
//! WebAssembly stack until the promise settles. That only works inside an export the page wrapped
//! with `WebAssembly.promising`, which is why opening the libraries is a raw export
//! ([`crate::krusty_open`]) rather than a `wasm_bindgen` method.
//!
//! Inflating stays native. `DecompressionStream("deflate-raw")` was measured as the host's inflate
//! and was slower than `flate2` in Wasm: a KLIB opens through about a thousand small entries, and
//! a stream per entry costs more than inflating them in place (486 ms against less).

use std::io;

use krusty::klib::archive_host::{ArchiveHost, NativeArchiveHost};

#[link(wasm_import_module = "./archive-host.mjs")]
extern "C" {
    /// Write the SHA-256 digest of the bytes at `bytes` to the 32 bytes at `digest`.
    fn sha256(bytes: *const u8, len: usize, digest: *mut u8);
}

pub(crate) struct BrowserArchiveHost;

impl ArchiveHost for BrowserArchiveHost {
    fn inflate(&self, deflated: &[u8], size: usize) -> io::Result<Vec<u8>> {
        NativeArchiveHost.inflate(deflated, size)
    }

    fn sha256(&self, bytes: &[u8]) -> [u8; 32] {
        let mut digest = [0u8; 32];
        // SAFETY: `digest` is 32 live bytes and the host writes exactly 32.
        unsafe { sha256(bytes.as_ptr(), bytes.len(), digest.as_mut_ptr()) };
        digest
    }
}

//! The C library headers krusty reads for a Linux target: Zig's merged glibc header tree, vendored
//! under `libc/` and embedded by `build.rs`. A target's tree is its architecture's directories
//! merged, the first directory holding a header winning, so reading it needs no sysroot, no download
//! and no C library on the build machine. See `libc/README.md` for where the files come from.

use std::collections::HashMap;
use std::io::Read as _;
use std::sync::OnceLock;

use crate::{Arch, NativeTarget, Os};

/// One target's headers, by path below the include root (`sys/stat.h`).
#[derive(Debug)]
pub(crate) struct HeaderTree {
    files: HashMap<Box<str>, Box<str>>,
}

impl HeaderTree {
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.files.get(name).map(|text| &**text)
    }

    fn decode(compressed: &[u8]) -> Result<Self, String> {
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(compressed)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("the embedded C library headers are corrupt: {error}"))?;
        let mut files = HashMap::new();
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            let name = take_part(&mut rest)?;
            let text = take_part(&mut rest)?;
            files.insert(name, text);
        }
        Ok(Self { files })
    }
}

/// One length-prefixed string off the front of `rest`.
fn take_part(rest: &mut &[u8]) -> Result<Box<str>, String> {
    let corrupt = || "the embedded C library headers are truncated".to_string();
    let (length, tail) = rest.split_first_chunk::<8>().ok_or_else(corrupt)?;
    let length = usize::try_from(u64::from_le_bytes(*length)).map_err(|_| corrupt())?;
    let (text, tail) = tail.split_at_checked(length).ok_or_else(corrupt)?;
    *rest = tail;
    std::str::from_utf8(text)
        .map(Box::from)
        .map_err(|error| error.to_string())
}

/// The headers of `target`'s C library, decoded on first use.
pub(crate) fn tree(target: NativeTarget) -> Result<&'static HeaderTree, String> {
    static X86_64: OnceLock<Result<HeaderTree, String>> = OnceLock::new();
    static AARCH64: OnceLock<Result<HeaderTree, String>> = OnceLock::new();
    let (cell, compressed): (_, &[u8]) = match (target.os, target.arch) {
        (Os::Linux, Arch::X86_64) => (
            &X86_64,
            include_bytes!(concat!(env!("OUT_DIR"), "/libc_x86_64.bin")),
        ),
        (Os::Linux, Arch::Aarch64) => (
            &AARCH64,
            include_bytes!(concat!(env!("OUT_DIR"), "/libc_aarch64.bin")),
        ),
        _ => return Err(format!("krusty carries no C library headers for {target}")),
    };
    cell.get_or_init(|| HeaderTree::decode(compressed))
        .as_ref()
        .map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_target_reads_its_own_architecture_directories_before_the_shared_ones() {
        let x86 = tree(NativeTarget::new(Arch::X86_64, Os::Linux)).expect("x86-64 headers");
        let arm = tree(NativeTarget::new(Arch::Aarch64, Os::Linux)).expect("AArch64 headers");
        // Shared by both, from `generic-glibc`.
        for tree in [x86, arm] {
            assert!(tree
                .get("stdio.h")
                .is_some_and(|text| text.contains("fopen")));
            assert!(tree.get("linux/limits.h").is_some());
        }
        // The word size is the target's own.
        let word = |headers: &HeaderTree| headers.get("bits/wordsize.h").map(str::to_owned);
        assert_ne!(word(x86), word(arm));
        assert!(x86.get("no/such/header.h").is_none());
    }
}

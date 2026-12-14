//! The facts about each supported native target that both the build script and the compiler need.
//!
//! `build.rs` compiles the runtime once per target and files each object set under the whole
//! target, operating system and architecture; the compiler names targets, checks produced
//! binaries, and picks the prebuilt objects to link. Both must agree on which targets exist and on
//! each one's triple and ELF machine number. Kept in two places, a target added or changed on one
//! side would still build, so they are kept here once. The architecture's other ELF facts, such as
//! the page size its executables are laid out for, sit beside the machine number so that each fact
//! about a target's ELF files has one source. This module depends on nothing but `core`: the build
//! script includes it by `#[path]`, before the crate it belongs to exists.

/// A supported instruction set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Arch {
    X86_64,
    Aarch64,
    Riscv64,
}

/// A supported operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OperatingSystem {
    Linux,
    Windows,
    MacOs,
}

pub use OperatingSystem as Os;

/// Every target the runtime has a syscall and entry-point implementation for, in the order the
/// build script builds them and the compiler lists them.
pub const SUPPORTED: [(Arch, Os); 5] = [
    (Arch::X86_64, Os::Linux),
    (Arch::Aarch64, Os::Linux),
    (Arch::Riscv64, Os::Linux),
    (Arch::X86_64, Os::Windows),
    (Arch::Aarch64, Os::MacOs),
];

impl Arch {
    /// The spelling in an LLVM target triple.
    pub const fn triple_name(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
            Self::Riscv64 => "riscv64",
        }
    }

    /// The `EM_*` machine number an ELF header carries, so an object or a produced binary can be
    /// checked against the target it was built for rather than assumed correct.
    pub const fn elf_machine(self) -> u16 {
        match self {
            Self::X86_64 => 62,
            Self::Aarch64 => 183,
            Self::Riscv64 => 243,
        }
    }

    /// The largest page size a Linux kernel for this architecture can run with: what a static
    /// executable's loadable segments are aligned to, and how far apart they must start.
    ///
    /// The kernel maps each `PT_LOAD` segment in whole pages of whatever size it was built with,
    /// so two segments that share a page at that size overlap, and the later mapping replaces the
    /// earlier one's permissions or bytes. An executable laid out for 4 KiB pages therefore breaks
    /// on an AArch64 kernel built for 16 or 64 KiB pages, which distributions ship; 64 KiB is the
    /// largest AArch64 Linux supports and what `ld.lld` and GNU ld use there. x86_64 Linux maps
    /// user memory in 4 KiB pages only, and so does RISC-V Linux (its larger sizes are huge pages,
    /// which never back an executable's segments), which is again what both linkers use.
    pub const fn max_page_size(self) -> u64 {
        match self {
            Self::X86_64 => 0x1000,
            Self::Aarch64 => 0x1_0000,
            Self::Riscv64 => 0x1000,
        }
    }

    /// The flags this architecture's runtime objects are compiled with, beyond the ones every
    /// target shares.
    ///
    /// `-fno-pic` and a small code model keep the objects free of GOT/PLT machinery: the output is
    /// a static executable at a fixed address, so absolute 32-bit relocations are fine and
    /// simplest. RISC-V's clang does not take `-mcmodel=small` (its equivalent is the default
    /// `medlow`), and `-mno-relax` keeps linker-relaxation relocations out of its objects: krusty's
    /// own linker applies relocations and relaxes nothing.
    pub const fn runtime_cflags(self) -> &'static [&'static str] {
        match self {
            Self::X86_64 => &["-mcmodel=small", "-fcf-protection=none"],
            Self::Aarch64 => &["-mcmodel=small"],
            Self::Riscv64 => &["-mno-relax"],
        }
    }
}

impl Os {
    /// The spelling in an LLVM target triple.
    pub const fn triple_name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::MacOs => "macos",
        }
    }
}

/// The triple passed to the C compiler for `arch` on `os`. The `gnu` component names the ABI, not a
/// libc: the emitted program is freestanding and links against no C library.
pub fn triple(arch: Arch, os: Os) -> String {
    match os {
        Os::Linux => format!("{}-unknown-linux-gnu", arch.triple_name()),
        Os::Windows => format!("{}-pc-windows-msvc", arch.triple_name()),
        Os::MacOs => format!("{}-apple-darwin", arch.triple_name()),
    }
}

//! Links native program objects with the embedded runtime into executable images.
//!
//! Linux links ELF objects directly. Windows links COFF objects into a PE32+ image, with
//! loader-managed imports for the OS APIs the runtime uses.

mod abi;
mod coff_input;
mod dynamic;
mod elf;
#[cfg(test)]
mod fixture;
mod interface_records;
mod interface_stubs;
mod interface_tables;
mod libraries;
mod macho_fixups;
mod macho_image;
mod macho_input;
mod macho_link;
mod macho_relocation;
mod macho_signature;
mod pe_image;
mod pe_imports;
mod pe_link;
mod pe_relocation;
mod portable_interface_records;
mod reachability;
mod relocate;

pub use libraries::{Export, ExportKind, ImportLibrary};

use super::prebuilt;
use crate::{Arch, NativeTarget, Os};

/// Why a link failed. Each names what a user (or the emitter's author) needs to act on.
#[derive(Debug, PartialEq, Eq)]
pub enum ProgramLinkError {
    /// krusty was built without a prebuilt runtime for this target (no C cross-compiler at
    /// build time), so there is nothing to link against.
    NoRuntime(NativeTarget),
    /// An input object could not be parsed as an ELF relocatable, or is malformed.
    Parse(String),
    /// An input object is a well-formed relocatable for a different machine, word size or byte
    /// order than the target's.
    ForeignObject(String),
    /// A symbol was referenced and nothing defines it.
    UndefinedSymbol(String),
    /// Two objects define the same global.
    DuplicateSymbol(String),
    /// A relocation kind the linker does not implement for this architecture.
    UnsupportedRelocation { arch: Arch, r_type: u32 },
    /// A relocation's value does not fit its field: the image is laid out wrong for this code model.
    RelocationOutOfRange(String),
    /// A section or symbol shape the linker does not model.
    Unsupported(String),
    /// A library's loader name or one of its exported names cannot be written into the image
    /// exactly as given.
    InvalidLibrary(String),
    /// An input's ELF flags or build attributes name an ABI the target does not use, or one the
    /// other inputs' cannot be combined with.
    IncompatibleAbi {
        input: String,
        mismatch: AbiMismatch,
    },
    /// An input (named as `input`) relocates `section` with a relocation table other than
    /// `SHT_RELA`, whose addends the linker does not read.
    UnsupportedRelocationTable {
        input: String,
        section: String,
        table: RelocationTable,
    },
}

/// How an input's stated ABI conflicts with the target's or another input's. Only RISC-V objects
/// state one; see `abi.rs` for what the psABI requires and why each check is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AbiMismatch {
    /// `EF_RISCV_FLOAT_ABI` is not the target's.
    RiscvFloatAbi {
        found: RiscvFloatAbi,
        expected: RiscvFloatAbi,
    },
    /// `EF_RISCV_RVE`: the RV64E base ISA and its `lp64e` ABI.
    RiscvRve,
    /// `EF_RISCV_RV64ILP32`: 32-bit pointers on RV64.
    RiscvRv64Ilp32,
    /// `e_flags` bits the psABI reserves or leaves to vendors.
    RiscvUnknownFlags(u32),
    /// `Tag_RISCV_stack_align` is not the target ABI's.
    RiscvStackAlign { found: u64, expected: u64 },
    /// `Tag_RISCV_arch` names an instruction set that is not RV64I.
    RiscvArch(String),
    /// `Tag_RISCV_unaligned_access` carries a value the psABI does not define.
    RiscvUnknownUnalignedAccess(u64),
    /// Deprecated `Tag_RISCV_priv_spec*` attributes name different versions.
    RiscvPrivSpec {
        found: RiscvPrivSpec,
        other_input: String,
        other: RiscvPrivSpec,
    },
    /// `Tag_RISCV_atomic_abi` is A6C where another input's is A7, or the other way round.
    RiscvAtomicAbi {
        found: RiscvAtomicAbi,
        other_input: String,
        other: RiscvAtomicAbi,
    },
    /// `Tag_RISCV_atomic_abi` carries a value the psABI does not define.
    RiscvUnknownAtomicAbi(u64),
    /// `Tag_RISCV_x3_reg_usage` disagrees with another input's use of `x3`/`gp`.
    RiscvX3Usage {
        found: u64,
        other_input: String,
        other: u64,
    },
    /// An unrecognized RISC-V attribute whose tag makes it mandatory.
    RiscvUnknownMandatoryAttribute(u64),
}

/// The deprecated privileged-specification version encoded by tags 8, 10 and 12.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RiscvPrivSpec {
    pub major: u64,
    pub minor: u64,
    pub revision: u64,
}

/// A RISC-V floating-point calling convention, as `EF_RISCV_FLOAT_ABI` states it for RV64.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiscvFloatAbi {
    Soft,
    Single,
    Double,
    Quad,
}

/// A RISC-V mapping of atomic operations to instructions (`Tag_RISCV_atomic_abi`), among the two
/// that cannot be mixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiscvAtomicAbi {
    A6C,
    A7,
}

impl std::fmt::Display for RiscvFloatAbi {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Soft => "lp64 (soft-float)",
            Self::Single => "lp64f (single-float)",
            Self::Double => "lp64d (double-float)",
            Self::Quad => "lp64q (quad-float)",
        })
    }
}

impl std::fmt::Display for RiscvAtomicAbi {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::A6C => "A6C",
            Self::A7 => "A7",
        })
    }
}

impl std::fmt::Display for RiscvPrivSpec {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.revision)
    }
}

fn riscv_x3_usage(value: u64) -> String {
    match value {
        0 => "a fixed register with unknown purpose".to_string(),
        1 => "the global pointer".to_string(),
        2 => "the shadow-stack pointer".to_string(),
        3 => "a temporary register".to_string(),
        4..=1023 => format!("reserved standard platform use {value}"),
        1024..=2047 => format!("nonstandard platform use {value}"),
        _ => format!("undefined use {value}"),
    }
}

/// Read after the input's name: "input 1 is built for …".
impl std::fmt::Display for AbiMismatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RiscvFloatAbi { found, expected } => write!(
                formatter,
                "is built for the {found} ABI, but the target uses {expected}; objects for \
                 different floating-point ABIs pass arguments in different registers and cannot \
                 be linked"
            ),
            Self::RiscvRve => formatter.write_str(
                "is built for RV64E (EF_RISCV_RVE: 16 integer registers, the lp64e ABI); the \
                 target is RV64I with the lp64d ABI",
            ),
            Self::RiscvRv64Ilp32 => formatter.write_str(
                "is built for the RV64ILP32 ABI (EF_RISCV_RV64ILP32: 32-bit pointers); the \
                 target's lp64d ABI has 64-bit pointers",
            ),
            Self::RiscvUnknownFlags(bits) => write!(
                formatter,
                "sets ELF flags {bits:#x}, which the RISC-V psABI reserves or leaves to vendors; \
                 krusty's linker cannot tell whether the object suits the target"
            ),
            Self::RiscvStackAlign { found, expected } => write!(
                formatter,
                "assumes a {found}-byte-aligned stack (Tag_RISCV_stack_align); the target's ABI \
                 aligns it to {expected} bytes"
            ),
            Self::RiscvArch(isa) => write!(
                formatter,
                "is built for `{isa}` (Tag_RISCV_arch), which is not an RV64I instruction set"
            ),
            Self::RiscvUnknownUnalignedAccess(value) => write!(
                formatter,
                "sets Tag_RISCV_unaligned_access to undefined value {value}; the psABI defines \
                 only 0 (no unaligned accesses) and 1 (may use unaligned accesses)"
            ),
            Self::RiscvPrivSpec {
                found,
                other_input,
                other,
            } => write!(
                formatter,
                "requires privileged specification {found} (Tag_RISCV_priv_spec*), which cannot \
                 be linked with {other_input}'s {other}"
            ),
            Self::RiscvAtomicAbi {
                found,
                other_input,
                other,
            } => write!(
                formatter,
                "maps atomics by the {found} atomic ABI (Tag_RISCV_atomic_abi), which cannot be \
                 linked with {other_input}'s {other}: they order sequentially consistent loads and \
                 stores with different fences"
            ),
            Self::RiscvUnknownAtomicAbi(value) => write!(
                formatter,
                "sets Tag_RISCV_atomic_abi to undefined value {value}; the psABI defines only 0 \
                 (UNKNOWN), 1 (A6C), 2 (A6S) and 3 (A7)"
            ),
            Self::RiscvX3Usage {
                found,
                other_input,
                other,
            } => write!(
                formatter,
                "uses x3/gp as {} (Tag_RISCV_x3_reg_usage), which cannot be linked with \
                 {other_input}, which uses it as {}",
                riscv_x3_usage(*found),
                riscv_x3_usage(*other)
            ),
            Self::RiscvUnknownMandatoryAttribute(tag) => write!(
                formatter,
                "uses unrecognized mandatory RISC-V attribute tag {tag}; the psABI requires an \
                 error instead of ignoring tags whose value modulo 128 is below 64"
            ),
        }
    }
}

/// A relocation table the linker refuses, because its addends are not stored beside each entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelocationTable {
    /// `SHT_REL`: each addend is the value already in the field the entry patches.
    Rel,
    /// `SHT_CREL`: entries in a compact encoding, with addends present or implicit.
    Crel,
}

impl std::fmt::Display for RelocationTable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Rel => "SHT_REL relocations, whose addends are implicit in the bytes they patch",
            Self::Crel => "SHT_CREL (compact) relocations",
        })
    }
}

impl std::fmt::Display for ProgramLinkError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoRuntime(target) => write!(
                formatter,
                "krusty was built without the native runtime for {target} (no C cross-compiler was \
                 available when krusty was built; install clang and rebuild krusty)"
            ),
            Self::Parse(what) => write!(formatter, "cannot read object: {what}"),
            Self::ForeignObject(what) => write!(formatter, "wrong kind of object: {what}"),
            Self::UndefinedSymbol(name) => write!(formatter, "undefined symbol `{name}`"),
            Self::DuplicateSymbol(name) => write!(formatter, "symbol `{name}` is defined twice"),
            Self::UnsupportedRelocation { arch, r_type } => write!(
                formatter,
                "relocation type {r_type} is not implemented for {arch:?}"
            ),
            Self::RelocationOutOfRange(what) => {
                write!(formatter, "relocation out of range: {what}")
            }
            Self::Unsupported(what) => write!(formatter, "{what}"),
            Self::InvalidLibrary(what) => write!(formatter, "{what}"),
            Self::IncompatibleAbi { input, mismatch } => write!(formatter, "{input} {mismatch}"),
            Self::UnsupportedRelocationTable {
                input,
                section,
                table,
            } => write!(
                formatter,
                "{input} relocates `{section}` with {table}; krusty's linker reads only SHT_RELA \
                 relocations, which the x86_64, AArch64 and RISC-V psABIs specify"
            ),
        }
    }
}

impl std::error::Error for ProgramLinkError {}

/// Link a program's objects with the prebuilt runtime for `target` into a static executable.
///
/// The returned bytes are an executable for the selected target.
pub fn link_program(
    program_objects: &[&[u8]],
    target: NativeTarget,
) -> Result<Vec<u8>, ProgramLinkError> {
    link_program_with_libraries(program_objects, &[], target)
}

/// Link a program's objects with the prebuilt runtime for `target`, importing every function they
/// reference and do not define from `libraries` (searched in order, as `-l` options are).
///
/// A program that imports nothing is the same static executable [`link_program`] produces; one
/// that does is dynamically linked, names the libraries it imports from, and is started by the
/// target's dynamic loader. See `dynamic.rs` for its shape.
pub fn link_program_with_libraries(
    program_objects: &[&[u8]],
    libraries: &[ImportLibrary],
    target: NativeTarget,
) -> Result<Vec<u8>, ProgramLinkError> {
    let runtime = prebuilt::runtime_objects(target).ok_or(ProgramLinkError::NoRuntime(target))?;
    let mut inputs: Vec<&[u8]> = program_objects.to_vec();
    inputs.extend(runtime.iter().map(|(_, bytes)| *bytes));
    match target.os {
        Os::Linux => elf::link(&inputs, libraries, target),
        Os::Windows if libraries.is_empty() => {
            pe_link::link(&inputs, "kt_process_start").map_err(|error| match error {
                pe_link::LinkError::UndefinedSymbol(name) => {
                    ProgramLinkError::UndefinedSymbol(name.to_string())
                }
                pe_link::LinkError::Interface(error) => error,
                error => ProgramLinkError::Unsupported(format!("Windows link: {error}")),
            })
        }
        Os::MacOs if libraries.is_empty() => {
            macho_link::link(&inputs).map_err(|error| match error {
                macho_link::LinkError::UndefinedSymbol(name) => ProgramLinkError::UndefinedSymbol(
                    name.strip_prefix('_').unwrap_or(name).to_string(),
                ),
                macho_link::LinkError::Interface(error) => error,
                error => ProgramLinkError::Unsupported(format!("macOS link: {error}")),
            })
        }
        Os::MacOs => Err(ProgramLinkError::Unsupported(
            "macOS linking with user-provided libraries is not supported".to_string(),
        )),
        Os::Windows => Err(ProgramLinkError::Unsupported(
            "Windows linking with user-provided libraries is not supported".to_string(),
        )),
    }
}

/// The embedded names used to identify runtime calls during object generation.
pub fn runtime_symbols(
    target: NativeTarget,
) -> Result<krusty::fx_hash::HashSet<String>, ProgramLinkError> {
    if target.os == Os::Linux {
        return elf::runtime_symbols(target);
    }
    let mut names = krusty::fx_hash::HashSet::default();
    for (name, bytes) in prebuilt::runtime_objects(target).unwrap_or_default() {
        let mut collect = |symbol: &str| {
            names.insert(symbol.to_owned());
        };
        let result = match target.os {
            Os::MacOs => macho_input::visit_runtime_symbols(bytes, &mut collect)
                .map_err(|error| format!("{error:?}")),
            Os::Windows => coff_input::visit_runtime_symbols(bytes, &mut collect)
                .map_err(|error| error.to_string()),
            Os::Linux => unreachable!("ELF runtime symbols are read above"),
        };
        result
            .map_err(|error| ProgramLinkError::Parse(format!("runtime object {name}: {error}")))?;
    }
    Ok(names)
}

/// The runtime symbols `target`'s prebuilt runtime defines weakly: the defaults a program overrides
/// by defining the symbol itself.
pub fn runtime_weak_symbols(
    target: NativeTarget,
) -> Result<krusty::fx_hash::HashSet<String>, ProgramLinkError> {
    if target.os == Os::Linux {
        return elf::runtime_weak_symbols(target);
    }
    let mut names = krusty::fx_hash::HashSet::default();
    for (name, bytes) in prebuilt::runtime_objects(target).unwrap_or_default() {
        let mut collect = |symbol: &str| {
            names.insert(symbol.to_owned());
        };
        let result = match target.os {
            Os::MacOs => macho_input::visit_runtime_weak_symbols(bytes, &mut collect)
                .map_err(|error| format!("{error:?}")),
            Os::Windows => coff_input::visit_runtime_weak_symbols(bytes, &mut collect)
                .map_err(|error| error.to_string()),
            Os::Linux => unreachable!("ELF weak symbols are read above"),
        };
        result
            .map_err(|error| ProgramLinkError::Parse(format!("runtime object {name}: {error}")))?;
    }
    Ok(names)
}

/// Whether this build of krusty can link native programs for `target` at all.
pub fn can_link(target: NativeTarget) -> bool {
    prebuilt::runtime_objects(target).is_some()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use object::SectionKind;

    use super::fixture::{linux, Image, Obj};
    use super::*;

    /// Whether a test over the real prebuilt runtime can run for `target`. Only a build without a
    /// C compiler has no runtime, and CI must not be one: there, a missing runtime fails the test
    /// instead.
    fn runtime_for(target: NativeTarget) -> bool {
        if can_link(target) {
            return true;
        }
        assert!(
            std::env::var_os("CI").is_none(),
            "CI must build the native runtime for {target}, but krusty was built without it"
        );
        false
    }

    /// A `kt_program_entry` that returns at once, in `arch`'s instructions.
    fn returning_entry(arch: Arch) -> Obj {
        let ret = match arch {
            Arch::X86_64 => vec![0xc3],
            Arch::Aarch64 => 0xd65f_03c0u32.to_le_bytes().to_vec(),
            Arch::Riscv64 => 0x0000_8067u32.to_le_bytes().to_vec(),
        };
        let mut program = Obj::new(arch);
        let text = program.section(".text", SectionKind::Text, &ret, 4);
        program.define("kt_program_entry", text, 0);
        program
    }

    /// Linking with NO program objects reads every prebuilt runtime object, resolves what it can,
    /// and names the one symbol a program is expected to supply.
    #[test]
    fn the_runtime_alone_is_missing_only_the_program_entry() {
        for target in NativeTarget::ALL
            .iter()
            .copied()
            .filter(|target| target.os == crate::Os::Linux)
        {
            if !runtime_for(target) {
                continue;
            }
            match link_program(&[], target) {
                Err(ProgramLinkError::UndefinedSymbol(name)) => {
                    assert_eq!(name, "kt_program_entry", "{target}");
                }
                other => {
                    panic!("{target}: expected the program entry to be missing, got {other:?}")
                }
            }
        }
    }

    /// The smallest program — a `kt_program_entry` that returns at once — links against the real
    /// runtime on every target, into an executable for that machine whose entry is inside its
    /// code and whose `e_flags` are what its objects merge to.
    #[test]
    fn a_program_links_against_the_runtime_on_every_target() {
        for target in NativeTarget::ALL
            .iter()
            .copied()
            .filter(|target| target.os == crate::Os::Linux)
        {
            if !runtime_for(target) {
                continue;
            }
            let program = returning_entry(target.arch);
            let bytes = link_program(&[&program.bytes()], target)
                .unwrap_or_else(|error| panic!("{target}: {error}"));
            let image = Image(&bytes);
            assert_eq!(image.machine(), target.arch.elf_machine(), "{target}");
            // The program says only lp64d; the runtime's clang objects add compressed code.
            let flags = match target.arch {
                Arch::X86_64 | Arch::Aarch64 => 0,
                Arch::Riscv64 => 0x5, // EF_RISCV_RVC | EF_RISCV_FLOAT_ABI_DOUBLE
            };
            assert_eq!(image.flags(), flags, "{target}");
            assert!(
                (0x40_0000..image.data()).contains(&image.entry()),
                "{target}: entry {:#x} is outside the executable segment",
                image.entry()
            );
        }
    }

    /// A program whose `kt_program_entry` reads a pointer from `.data` to a value in `.rodata`
    /// and returns only if the value is 42; otherwise it exits with the value it found, so a
    /// mislinked program cannot pass by returning. Every architecture reaches `.data` by
    /// PC-relative code and `.rodata` by an absolute 64-bit word, so both kinds of reference must
    /// be right. Each instruction word is what `llvm-mc` encodes for the instruction shown.
    fn answer_program(arch: Arch) -> Obj {
        let mut program = Obj::new(arch);
        let text = match arch {
            #[rustfmt::skip]
            Arch::X86_64 => program.section(".text", SectionKind::Text, &[
                0x48, 0x8b, 0x05, 0, 0, 0, 0,   // 0:  mov rax, [rip + pointer]
                0x8b, 0x38,                     // 7:  mov edi, [rax]
                0x83, 0xff, 0x2a,               // 9:  cmp edi, 42
                0x75, 0x01,                     // 12: jne 15
                0xc3,                           // 14: ret
                0xb8, 0x3c, 0, 0, 0,            // 15: mov eax, 60 (exit)
                0x0f, 0x05,                     // 20: syscall
            ], 16),
            Arch::Aarch64 => program.text_words(&[
                0x9000_0000, // 0:  adrp x0, pointer
                0xf940_0000, // 4:  ldr x0, [x0, :lo12:pointer]
                0xb940_0000, // 8:  ldr w0, [x0]
                0x7100_a81f, // 12: cmp w0, #42
                0x5400_0041, // 16: b.ne 24
                0xd65f_03c0, // 20: ret
                0xd280_0ba8, // 24: mov x8, #93 (exit)
                0xd400_0001, // 28: svc #0
            ]),
            Arch::Riscv64 => program.text_words(&[
                0x0000_0517, // 0:  auipc a0, %pcrel_hi(pointer)
                0x0005_3503, // 4:  ld a0, %pcrel_lo(0b)(a0)
                0x0005_2503, // 8:  lw a0, 0(a0)
                0x02a0_0293, // 12: li t0, 42
                0x0055_1463, // 16: bne a0, t0, 24
                0x0000_8067, // 20: ret
                0x05d0_0893, // 24: li a7, 93 (exit)
                0x0000_0073, // 28: ecall
            ]),
        };
        let rodata = program.section(".rodata", SectionKind::ReadOnlyData, &[42, 0, 0, 0], 4);
        let data = program.section(".data", SectionKind::Data, &[0; 8], 8);
        program.define("kt_program_entry", text, 0);
        let answer = program.local("answer", rodata, 0);
        let pointer = program.local("pointer", data, 0);
        match arch {
            Arch::X86_64 => {
                program.reloc(text, 3, pointer, -4, 2); // R_X86_64_PC32
                program.reloc(data, 0, answer, 0, 1); // R_X86_64_64
            }
            Arch::Aarch64 => {
                program.reloc(text, 0, pointer, 0, 275); // R_AARCH64_ADR_PREL_PG_HI21
                program.reloc(text, 4, pointer, 0, 286); // R_AARCH64_LDST64_ABS_LO12_NC
                program.reloc(data, 0, answer, 0, 257); // R_AARCH64_ABS64
            }
            Arch::Riscv64 => {
                let hi = program.local(".Lpcrel_hi0", text, 0);
                program.reloc(text, 0, pointer, 0, 23); // R_RISCV_PCREL_HI20
                program.reloc(text, 4, hi, 0, 24); // R_RISCV_PCREL_LO12_I
                program.reloc(data, 0, answer, 0, 2); // R_RISCV_64
            }
        }
        program
    }

    /// How this host can run an executable for `target`: directly when it IS the target, else
    /// through a QEMU user-mode emulator (`qemu-aarch64`, `qemu-riscv64`, `qemu-x86_64`) found on
    /// `PATH` when the host runs the target's operating system. `None` when it cannot.
    fn runner(target: NativeTarget) -> Option<Option<PathBuf>> {
        let host = NativeTarget::host()?;
        if host == target {
            return Some(None);
        }
        if host.os != target.os {
            return None;
        }
        let emulator = format!("qemu-{}", target.arch.triple_name());
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|directory| directory.join(&emulator))
            .find(|candidate| candidate.is_file())
            .map(Some)
    }

    /// Run `executable`, directly or under `emulator`, and capture its output.
    fn run(executable: &Path, emulator: Option<&Path>) -> std::io::Result<std::process::Output> {
        let (program, args): (OsString, Vec<OsString>) = match emulator {
            None => (executable.into(), Vec::new()),
            Some(emulator) => (emulator.into(), vec![executable.into()]),
        };
        retry_text_file_busy(|| std::process::Command::new(&program).args(&args).output())
    }

    /// Another test thread forking while the file was open for writing leaves it "busy" until that
    /// child execs and closes the inherited descriptor. Retry that host race, but no program error.
    fn retry_text_file_busy<T>(mut run: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
        /// `ETXTBSY`. `ErrorKind::ExecutableFileBusy` is not stable yet.
        const TEXT_FILE_BUSY: i32 = 26;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            match run() {
                Err(error)
                    if error.raw_os_error() == Some(TEXT_FILE_BUSY)
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                other => return other,
            }
        }
    }

    #[test]
    fn running_a_fresh_executable_retries_text_file_busy() {
        let mut attempts = 0;
        let output = retry_text_file_busy(|| {
            attempts += 1;
            if attempts == 1 {
                Err(std::io::Error::from_raw_os_error(26))
            } else {
                Ok("ran")
            }
        })
        .expect("the transient host race is retried");
        assert_eq!((output, attempts), ("ran", 2));
    }

    /// A program linked against the real runtime RUNS, for every target this host can run: its
    /// own natively, and any other through a QEMU user-mode emulator on `PATH`. `_start` calls
    /// `kt_program_entry`, which returns, and the runtime exits with status 0. A target the host
    /// cannot run is still linked, so a link failure shows on every host.
    #[test]
    fn a_program_linked_against_the_runtime_runs_where_this_host_can_run_it() {
        for target in NativeTarget::ALL
            .iter()
            .copied()
            .filter(|target| target.os == crate::Os::Linux)
        {
            if !runtime_for(target) {
                continue;
            }
            let program = answer_program(target.arch);
            let bytes = link_program(&[&program.bytes()], target)
                .unwrap_or_else(|error| panic!("{target}: {error}"));
            let Some(emulator) = runner(target) else {
                continue;
            };
            let path = std::env::temp_dir().join(format!(
                "krusty-linker-smoke-{target}-{}",
                std::process::id()
            ));
            std::fs::write(&path, &bytes).expect("write the executable");
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                    .expect("make the executable executable");
            }
            let output = run(&path, emulator.as_deref());
            let _ = std::fs::remove_file(&path);
            let output = output.expect("run the linked executable");
            assert_eq!(output.status.code(), Some(0), "{target}: {output:?}");
        }
    }

    /// The host's own copy of a shared library, by soname, from the directories a Debian-, Fedora-
    /// or Arch-style system keeps them in.
    fn host_library(soname: &str) -> Option<ImportLibrary> {
        let arch = NativeTarget::host()?.arch;
        let multiarch = format!("{}-linux-gnu", arch.triple_name());
        ["/lib", "/usr/lib", "/lib64", "/usr/lib64"]
            .iter()
            .flat_map(|root| [Path::new(root).join(&multiarch), PathBuf::from(root)])
            .map(|directory| directory.join(soname))
            .find_map(|path| {
                let bytes = std::fs::read(&path).ok()?;
                let what = path.display().to_string();
                Some(
                    ImportLibrary::from_elf_shared_object(&what, &bytes, arch, None)
                        .unwrap_or_else(|error| panic!("{what}: {error}")),
                )
            })
    }

    /// A `kt_program_entry` that writes what `zlibVersion()` returns, three bytes of it, to
    /// standard output through the C library's `write`, and returns.
    fn zlib_version_program(arch: Arch) -> Option<Obj> {
        let mut program = Obj::new(arch);
        let (text, calls) = match arch {
            #[rustfmt::skip]
            Arch::X86_64 => (program.section(".text", SectionKind::Text, &[
                0x48, 0x83, 0xec, 0x08,       // 0:  sub rsp, 8 (the stack is 16-aligned at calls)
                0xe8, 0, 0, 0, 0,             // 4:  call zlibVersion
                0x48, 0x89, 0xc6,             // 9:  mov rsi, rax
                0xbf, 1, 0, 0, 0,             // 12: mov edi, 1
                0xba, 3, 0, 0, 0,             // 17: mov edx, 3
                0xe8, 0, 0, 0, 0,             // 22: call write
                0x48, 0x83, 0xc4, 0x08,       // 27: add rsp, 8
                0xc3,                         // 31: ret
            ], 16), [(5, 4, -4), (23, 4, -4)]),
            Arch::Aarch64 => (
                program.text_words(&[
                    0xa9bf_7bfd, // 0:  stp x29, x30, [sp, #-16]!
                    0x9400_0000, // 4:  bl zlibVersion
                    0xaa00_03e1, // 8:  mov x1, x0
                    0x5280_0020, // 12: mov w0, #1
                    0x5280_0062, // 16: mov w2, #3
                    0x9400_0000, // 20: bl write
                    0xa8c1_7bfd, // 24: ldp x29, x30, [sp], #16
                    0xd65f_03c0, // 28: ret
                ]),
                [(4, 283, 0), (20, 283, 0)],
            ),
            Arch::Riscv64 => return None,
        };
        program.define("kt_program_entry", text, 0);
        for ((at, r_type, addend), name) in calls.into_iter().zip(["zlibVersion", "write"]) {
            let callee = program.undefined(name);
            program.reloc(text, at, callee, addend, r_type);
        }
        Some(program)
    }

    /// A `kt_program_entry` for x86-64 that calls each of `callees` in turn.
    fn x86_64_calls(callees: &[&str]) -> Obj {
        let mut program = Obj::new(Arch::X86_64);
        let mut code = vec![0x48, 0x83, 0xec, 0x08]; // sub rsp, 8
        for _ in callees {
            code.extend_from_slice(&[0xe8, 0, 0, 0, 0]); // call
        }
        code.extend_from_slice(&[0x48, 0x83, 0xc4, 0x08, 0xc3]); // add rsp, 8; ret
        let text = program.section(".text", SectionKind::Text, &code, 16);
        program.define("kt_program_entry", text, 0);
        for (index, callee) in callees.iter().enumerate() {
            let callee = program.undefined(callee);
            program.reloc(text, 5 + 5 * index as u64, callee, -4, 4);
        }
        program
    }

    /// Against the real runtime, which always contains the thread start: a program that imports
    /// a function and starts no thread links, and one that also starts a thread is refused until
    /// threads start through `pthread_create`.
    #[test]
    fn importing_is_refused_only_when_the_program_can_start_a_runtime_thread() {
        let target = linux(Arch::X86_64);
        if !runtime_for(target) {
            return;
        }
        let libz = || {
            ImportLibrary::new(
                "libz.so.1".to_string(),
                [(
                    "deflate".to_string(),
                    Export {
                        kind: ExportKind::Function,
                        version: None,
                    },
                )],
            )
            .expect("a valid library")
        };
        let imports_only = x86_64_calls(&["deflate"]);
        link_program_with_libraries(&[&imports_only.bytes()], &[libz()], target)
            .expect("a program that starts no thread links");
        let starts_a_thread = x86_64_calls(&["deflate", "kt_thread_start"]);
        assert_eq!(
            link_program_with_libraries(&[&starts_a_thread.bytes()], &[libz()], target)
                .expect_err("refused"),
            ProgramLinkError::Unsupported(
                "the program imports from libz.so.1 and can start threads with the runtime's \
                 `clone`, which gives the C library no state for them; starting threads through \
                 `pthread_create` for such a program is not implemented yet"
                    .to_string()
            )
        );
    }

    /// A program that calls into two shared libraries of the host — zlib, and the C library — is
    /// linked from what the libraries' files say, with no C toolchain, and RUNS: the loader binds
    /// both calls and the program prints the start of zlib's version, `1.x`.
    #[test]
    fn a_program_calling_host_shared_libraries_runs() {
        let Some(target) = NativeTarget::host() else {
            return;
        };
        if !runtime_for(target) {
            return;
        }
        let (Some(libc), Some(zlib)) = (host_library("libc.so.6"), host_library("libz.so.1"))
        else {
            assert!(
                std::env::var_os("CI").is_none(),
                "CI must have the C library and zlib installed"
            );
            return;
        };
        let Some(program) = zlib_version_program(target.arch) else {
            return;
        };
        let bytes = link_program_with_libraries(&[&program.bytes()], &[zlib, libc], target)
            .unwrap_or_else(|error| panic!("{target}: {error}"));
        let path = std::env::temp_dir().join(format!(
            "krusty-linker-dynamic-{target}-{}",
            std::process::id()
        ));
        std::fs::write(&path, &bytes).expect("write the executable");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .expect("make the executable executable");
        }
        let output = run(&path, None);
        let _ = std::fs::remove_file(&path);
        let output = output.expect("run the linked executable");
        assert_eq!(output.status.code(), Some(0), "{target}: {output:?}");
        assert!(
            output.stdout.starts_with(b"1.") && output.stdout.len() == 3,
            "{target}: {output:?}"
        );
    }

    /// The names the runtime defines are read out of its objects: its entry point and helpers are
    /// among them, and the symbol a PROGRAM supplies is not.
    #[test]
    fn the_runtime_symbols_are_what_the_runtime_defines() {
        for target in NativeTarget::ALL
            .iter()
            .copied()
            .filter(|target| target.os == crate::Os::Linux)
        {
            if !runtime_for(target) {
                assert!(runtime_symbols(target).expect("no runtime").is_empty());
                continue;
            }
            let names = runtime_symbols(target).unwrap_or_else(|error| panic!("{target}: {error}"));
            assert!(names.contains("_start"), "{target}: {names:?}");
            assert!(names.contains("kt_process_start"), "{target}: {names:?}");
            assert!(!names.contains("kt_program_entry"), "{target}: {names:?}");
        }
    }

    /// The weak names are the runtime's overridable defaults, read out of its objects: the setters
    /// the library exports for `GCInfoBuilder` are among them, and neither a strong definition of
    /// the runtime nor a name it only references is.
    #[test]
    fn the_runtime_weak_symbols_are_its_overridable_definitions() {
        for target in NativeTarget::ALL.iter().copied() {
            if !runtime_for(target) {
                assert!(runtime_weak_symbols(target).expect("no runtime").is_empty());
                continue;
            }
            let weak =
                runtime_weak_symbols(target).unwrap_or_else(|error| panic!("{target}: {error}"));
            assert!(
                weak.contains("Kotlin_Internal_GC_GCInfoBuilder_setEpoch"),
                "{target}: {weak:?}"
            );
            assert!(!weak.contains("_start"), "{target}: {weak:?}");
            assert!(!weak.contains("kt_program_entry"), "{target}: {weak:?}");
            let defined = runtime_symbols(target).expect("the runtime's symbols");
            assert!(weak.is_subset(&defined), "{target}: {weak:?}");
        }
    }

    /// A build with no runtime for the target says what to do about it, since the remedy is to
    /// rebuild krusty rather than to change the program.
    #[test]
    fn a_missing_runtime_names_its_remedy() {
        assert_eq!(
            ProgramLinkError::NoRuntime(linux(Arch::Riscv64)).to_string(),
            "krusty was built without the native runtime for linux-riscv64 (no C cross-compiler was \
             available when krusty was built; install clang and rebuild krusty)"
        );
    }
}

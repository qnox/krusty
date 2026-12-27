//! Static ELF64 linking.
//!
//! Layout is the simplest one that is correct: two `PT_LOAD` segments. The first is read+execute
//! and holds the ELF headers, every `.text`, then every read-only data section; the second is
//! read+write and holds every `.data`, then every `.bss` as memory beyond the file. The image is
//! linked at a fixed base, which is what lets the C runtime be compiled non-PIC with a small code
//! model and lets Cranelift emit absolute references — both then need only the handful of
//! relocation kinds implemented here.
//!
//! Read-only data sharing the executable segment is a simplification, not an oversight: a third
//! read-only segment is cheap to add when the runtime grows something worth protecting. The
//! decisions are recorded in `docs/NATIVE.md` ("The linker").
//!
//! Every input is untrusted in the sense that matters here: krusty's own code generator produces
//! some of them, and a bug there must surface as an error naming the object, never as a panic or a
//! write outside the section a relocation belongs to.

mod symbol_table;

use krusty::fx_hash::{HashMap, HashSet};

use object::read::elf::{ElfFile64, SectionHeader};
use object::read::{Object, ObjectComdat, ObjectSection, ObjectSymbol, RelocationTarget};
use object::{
    LittleEndian, RelocationFlags, SectionFlags, SectionIndex, SectionKind, SymbolIndex,
    SymbolKind, SymbolSection,
};

use super::super::associated_objects::{ASSOCIATED_OBJECTS_SECTION, SECTION_START, SECTION_STOP};
use super::super::interface_calls::is_implementations_section;
use super::super::prebuilt;
use super::abi;
use super::dynamic::{self, Imports, Tables};
use super::interface_stubs::{InterfaceStubs, Target};
use super::libraries::ImportLibrary;
use super::reachability;
use super::relocate::{relocate, Reloc};
use super::{ProgramLinkError, RelocationTable};
use crate::{Arch, NativeTarget};

/// Every input is a 64-bit little-endian relocatable; [`parse`] refuses anything else first.
pub(super) type Elf<'data> = ElfFile64<'data, LittleEndian>;

/// Where the executable segment begins, in memory and therefore where the file is mapped.
const BASE: u64 = 0x400000;
const EHDR_SIZE: u64 = 64;
const PHDR_SIZE: u64 = 56;
/// A static image's program headers: its two `PT_LOAD` segments.
const STATIC_PHDR_COUNT: u64 = 2;
/// A dynamically linked image's: `PT_PHDR`, `PT_INTERP`, the two `PT_LOAD`s, `PT_DYNAMIC` and
/// `PT_GNU_STACK`, in the order the gABI requires (`PT_PHDR` and `PT_INTERP` before any load).
const DYNAMIC_PHDR_COUNT: u64 = 6;
// The executable segment is mapped from file offset 0 at `BASE`, which `PT_LOAD` allows only if
// the two are congruent modulo the segment's alignment, the target's maximum page size.
const _: () = {
    let mut index = 0;
    while index < NativeTarget::ALL.len() {
        assert!(BASE.is_multiple_of(NativeTarget::ALL[index].arch.max_page_size()));
        index += 1;
    }
};
/// The most the image may span. Every target's small code model addresses (at most) the low 4 GiB,
/// so a larger image could not be relocated anyway; the bound also keeps layout arithmetic exact.
const IMAGE_LIMIT: u64 = 1 << 32;

/// Every global symbol the prebuilt runtime for `arch` DEFINES; empty when krusty was built without
/// a runtime for it, since then nothing can collide with a program's names.
///
/// The code generator asks for this so it never names a function of its own after one of them: a
/// Kotlin `fun cast(...)` becomes `kt_cast`, which is also the runtime's cast helper, and two
/// definitions of one symbol fail the link with nothing to say about where the Kotlin name was.
/// Reading the answer out of the runtime objects keeps it true as the runtime grows, which a list
/// written down beside them would not. A runtime object that cannot be read is an error rather
/// than a shorter list.
pub fn runtime_symbols(target: NativeTarget) -> Result<HashSet<String>, ProgramLinkError> {
    let mut names = HashSet::default();
    for (name, bytes) in prebuilt::runtime_objects(target).unwrap_or_default() {
        let file = parse(&format!("runtime object `{name}`"), bytes, target.arch)?;
        for symbol in file.symbols() {
            if !symbol.is_local() && !symbol.is_undefined() {
                names.insert(symbol_name(&symbol)?.to_string());
            }
        }
    }
    Ok(names)
}

/// Every global symbol the prebuilt runtime for `target` defines WEAKLY: the defaults a program
/// overrides by defining the symbol itself. The runtime calls each of them, so the library
/// function a Kotlin/Native library exports under one name (`@ExportForCppRuntime`) is called by
/// the runtime although no Kotlin body calls it. Empty when krusty was built without a runtime
/// for `target`; a runtime object that cannot be read is an error rather than a shorter list.
pub fn runtime_weak_symbols(target: NativeTarget) -> Result<HashSet<String>, ProgramLinkError> {
    let mut names = HashSet::default();
    for (name, bytes) in prebuilt::runtime_objects(target).unwrap_or_default() {
        let file = parse(&format!("runtime object `{name}`"), bytes, target.arch)?;
        for symbol in file.symbols() {
            if symbol.is_weak() && !symbol.is_local() && !symbol.is_undefined() {
                names.insert(symbol_name(&symbol)?.to_string());
            }
        }
    }
    Ok(names)
}

fn parse_error(error: object::Error) -> ProgramLinkError {
    ProgramLinkError::Parse(error.to_string())
}

pub(super) fn symbol_name<'data>(
    symbol: &impl ObjectSymbol<'data>,
) -> Result<&'data str, ProgramLinkError> {
    symbol.name().map_err(parse_error)
}

/// Read `bytes` (described as `what` in errors) as a relocatable object for `arch`.
///
/// The identification bytes, `e_type` and `e_machine` are checked by hand before anything else: an
/// object for another machine can otherwise parse cleanly and have its relocation numbers read as
/// this architecture's, which either fails as an unknown relocation or patches the wrong bits.
pub(super) fn parse<'data>(
    what: &str,
    bytes: &'data [u8],
    arch: Arch,
) -> Result<Elf<'data>, ProgramLinkError> {
    let foreign = |why: String| Err(ProgramLinkError::ForeignObject(format!("{what} {why}")));
    if bytes.len() < EHDR_SIZE as usize || !bytes.starts_with(b"\x7fELF") {
        return Err(ProgramLinkError::Parse(format!(
            "{what} is not an ELF object"
        )));
    }
    match bytes[4] {
        2 => {}
        1 => {
            return foreign(format!(
                "is a 32-bit ELF object; {arch:?} links 64-bit ones"
            ))
        }
        class => {
            return Err(ProgramLinkError::Parse(format!(
                "{what} has an unknown ELF class {class}"
            )))
        }
    }
    match bytes[5] {
        1 => {}
        2 => return foreign(format!("is big-endian; {arch:?} is little-endian")),
        data => {
            return Err(ProgramLinkError::Parse(format!(
                "{what} has an unknown ELF byte order {data}"
            )))
        }
    }
    let e_type = u16::from_le_bytes([bytes[16], bytes[17]]);
    if e_type != 1 {
        return Err(ProgramLinkError::Parse(format!(
            "{what} is not a relocatable object (e_type {e_type})"
        )));
    }
    let machine = u16::from_le_bytes([bytes[18], bytes[19]]);
    if machine != arch.elf_machine() {
        return foreign(format!(
            "is code for ELF machine {machine}, not {arch:?} (machine {})",
            arch.elf_machine()
        ));
    }
    let file =
        Elf::parse(bytes).map_err(|error| ProgramLinkError::Parse(format!("{what}: {error}")))?;
    refuse_implicit_addends(what, &file)?;
    Ok(file)
}

/// Refuse an object with any relocation table but `SHT_RELA`.
///
/// An `SHT_REL` entry has no addend field: its addend is what the field it patches already holds,
/// decoded as each relocation kind defines. `object` reports such an addend as 0, so applying the
/// entry as a `RELA` one would drop it and point the reference at the wrong place. `SHT_CREL`
/// packs entries into a variable-length encoding that may carry addends or leave them implicit
/// too. The x86_64, AArch64 and RISC-V psABIs all specify `RELA` for relocatable objects, and the
/// C compiler and code generator whose objects krusty links emit nothing else, so refusing the
/// other tables costs no real input, while reading them would need an implicit-addend decoder per
/// relocation kind that no input would ever exercise. Every table is refused, not only those that
/// patch loaded sections, so an object's shape decides the answer rather than which of its
/// sections the linker happens to read. With these refused, every relocation the linker applies
/// comes from a `RELA` table, and [`object::read::Relocation::addend`] is its exact addend.
fn refuse_implicit_addends(what: &str, file: &Elf) -> Result<(), ProgramLinkError> {
    for section in file.sections() {
        let header = section.elf_section_header();
        let table = match header.sh_type(LittleEndian) {
            object::elf::SHT_REL => RelocationTable::Rel,
            object::elf::SHT_CREL => RelocationTable::Crel,
            _ => continue,
        };
        let patched = SectionIndex(header.sh_info(LittleEndian) as usize);
        let section = file
            .section_by_index(patched)
            .ok()
            .and_then(|patched| patched.name().ok())
            .unwrap_or("?")
            .to_string();
        return Err(ProgramLinkError::UnsupportedRelocationTable {
            input: what.to_string(),
            section,
            table,
        });
    }
    Ok(())
}

/// Which output segment an input section lands in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Placement {
    Text,
    ReadOnly,
    Data,
    Bss,
}

fn placement(kind: SectionKind) -> Option<Placement> {
    Some(match kind {
        SectionKind::Text => Placement::Text,
        SectionKind::ReadOnlyData
        | SectionKind::ReadOnlyString
        | SectionKind::ReadOnlyDataWithRel => Placement::ReadOnly,
        SectionKind::Data => Placement::Data,
        SectionKind::UninitializedData => Placement::Bss,
        // Relocation tables, symbol tables, notes, `.comment`, debug info: consumed or dropped.
        _ => return None,
    })
}

/// Where the input section `name` of `kind` goes. The associated-object rows are always data: an
/// input may write its rows as read-only data (the runtime's anchor row is `static const`) or as
/// plain data (the rows codegen writes), and the two symbols that bound the rows only name them
/// when every input's rows lie side by side in one segment.
fn section_placement(name: &str, kind: SectionKind) -> Option<Placement> {
    if name == ASSOCIATED_OBJECTS_SECTION {
        return Some(Placement::Data);
    }
    placement(kind)
}

/// One input section's place in the output.
#[derive(Clone, Copy)]
struct Placed {
    vaddr: u64,
    /// Where its bytes start in the output file; `None` for `.bss`, which has none.
    file_offset: Option<u64>,
    /// Its size in memory: every offset into it (a symbol's, a relocation's) lies within this.
    size: u64,
}

/// Where everything goes: each input section's place, and the two segments that hold them.
struct Layout {
    placed: HashMap<(usize, SectionIndex), Placed>,
    /// The sections of a COMDAT group an earlier input already supplied, which are left out.
    discarded: HashSet<(usize, SectionIndex)>,
    /// The target's maximum page size ([`Arch::max_page_size`]): both segments' alignment.
    page: u64,
    /// End of the read+execute segment, which is mapped from file offset 0 at `BASE`.
    text_end: u64,
    /// Where the read+write segment starts in the file and in memory. Both are the first multiple
    /// of `page` past the executable segment, so they stay congruent modulo `page` as `PT_LOAD`
    /// requires, and no page of any size the kernel may use holds bytes of both segments.
    data_file_start: u64,
    data_vaddr_start: u64,
    /// The read+write segment's `.data` bytes, and its extent in memory including `.bss`.
    data_file_size: u64,
    data_mem_size: u64,
    /// Where the import stubs start, as an offset from `BASE` (which is also their file offset).
    stubs_at: u64,
    /// Where the interface stubs start, likewise.
    interface_stubs_at: u64,
    /// Where the interface tables start, likewise.
    interface_tables_at: u64,
}

/// Room the layout keeps for what the linker writes itself rather than copies from an input.
#[derive(Clone, Copy)]
struct Reserve {
    /// The start of the executable segment: the ELF and program headers, and in a dynamically
    /// linked image the read-only dynamic tables after them.
    headers: u64,
    /// Import stubs, placed after the program's code.
    stubs: u64,
    /// Interface stubs, placed after the import stubs.
    interface_stubs: u64,
    /// Interface tables, placed after the interface stubs.
    interface_tables: u64,
    /// The start of the writable segment: `.dynamic` and the offset table.
    writable: u64,
}

impl Layout {
    /// Where the bytes of the address `address` sit in the image, for an address the layout gave
    /// file bytes.
    fn file_offset(&self, address: u64) -> Option<u64> {
        if (BASE..BASE + self.text_end).contains(&address) {
            Some(address - BASE)
        } else if (self.data_vaddr_start..self.data_vaddr_start + self.data_file_size)
            .contains(&address)
        {
            Some(self.data_file_start + address - self.data_vaddr_start)
        } else {
            None
        }
    }

    fn new(files: &[Elf], page: u64, reserve: Reserve) -> Result<Self, ProgramLinkError> {
        for (file_index, file) in files.iter().enumerate() {
            for section in file.sections() {
                let name = section.name().unwrap_or("?");
                if matches!(
                    section.kind(),
                    SectionKind::Tls | SectionKind::UninitializedTls
                ) {
                    return Err(ProgramLinkError::Unsupported(format!(
                        "thread-local storage (section `{name}` of input {file_index}) is not \
                         supported by krusty's linker"
                    )));
                }
                let SectionFlags::Elf { sh_flags, .. } = section.flags() else {
                    continue;
                };
                // Notes and unwind tables are loadable but nothing in a krusty program reads them;
                // any other loadable section left out would be code or data silently missing.
                // Interface implementation records are read by the link itself.
                let unread = section.kind() == SectionKind::Note
                    || name == ".eh_frame"
                    || is_implementations_section(name);
                if sh_flags.contains(object::elf::SHF_ALLOC)
                    && section_placement(name, section.kind()).is_none()
                    && !unread
                {
                    return Err(ProgramLinkError::Unsupported(format!(
                        "section `{name}` of input {file_index} is loaded at run time, but is \
                         of a kind krusty's linker does not place"
                    )));
                }
            }
        }
        let mut layout = Self {
            placed: HashMap::default(),
            discarded: discarded_groups(files)?,
            page,
            text_end: 0,
            data_file_start: 0,
            data_vaddr_start: 0,
            data_file_size: 0,
            data_mem_size: 0,
            stubs_at: 0,
            interface_stubs_at: 0,
            interface_tables_at: 0,
        };
        // Executable segment: headers, then text and the import stubs, then read-only data.
        // Offsets equal virtual addresses minus BASE, since the segment is mapped from file
        // offset 0.
        let mut end = layout.place(files, Placement::Text, reserve.headers, |at| {
            (BASE + at, Some(at))
        })?;
        if reserve.stubs > 0 {
            layout.stubs_at = align_up(end, 16);
            end = layout.stubs_at + reserve.stubs;
        }
        if reserve.interface_stubs > 0 {
            layout.interface_stubs_at = align_up(end, 16);
            end = layout.interface_stubs_at + reserve.interface_stubs;
        }
        if reserve.interface_tables > 0 {
            layout.interface_tables_at = align_up(end, 8);
            end = layout.interface_tables_at + reserve.interface_tables;
        }
        end = layout.place(files, Placement::ReadOnly, end, |at| (BASE + at, Some(at)))?;
        layout.text_end = end;
        // Writable segment: data, then bss, starting on the next maximum-size page in the file as
        // well as in memory. Only its file offset and address need be congruent, so the file could
        // stay dense (as GNU ld and `ld.lld` keep it, by mapping one file page into both segments);
        // aligning the file offset too costs at most one page of padding and keeps every page of
        // the file in exactly one segment.
        let file_start = align_up(end, page);
        let vaddr_start = BASE + file_start;
        layout.data_file_start = file_start;
        layout.data_vaddr_start = vaddr_start;
        layout.data_file_size = layout.place(files, Placement::Data, reserve.writable, |at| {
            (vaddr_start + at, Some(file_start + at))
        })?;
        layout.data_mem_size =
            layout.place(files, Placement::Bss, layout.data_file_size, |at| {
                (vaddr_start + at, None)
            })?;
        if file_start + layout.data_mem_size > IMAGE_LIMIT {
            return Err(ProgramLinkError::Unsupported(
                "the program is larger than the 4 GiB its code model can address".into(),
            ));
        }
        Ok(layout)
    }

    /// Lay every section that belongs in `wanted` end to end from `cursor`, an offset within its
    /// segment, and return where they end. `locate` turns an offset into `(address, file offset)`.
    ///
    /// Empty sections are placed too: a symbol in one (a start or end marker, a zero-length array)
    /// still needs an address.
    fn place(
        &mut self,
        files: &[Elf],
        wanted: Placement,
        mut cursor: u64,
        locate: impl Fn(u64) -> (u64, Option<u64>),
    ) -> Result<u64, ProgramLinkError> {
        // The associated-object rows of every input end up side by side, after everything else,
        // so the two symbols that bound them name exactly those rows.
        let mut inputs: Vec<_> = files
            .iter()
            .enumerate()
            .flat_map(|(file_index, file)| {
                file.sections().map(move |section| (file_index, section))
            })
            .collect();
        inputs.sort_by_key(|(_, section)| section.name() == Ok(ASSOCIATED_OBJECTS_SECTION));
        for (file_index, section) in inputs {
            let name = section.name().unwrap_or("?");
            if section_placement(name, section.kind()) != Some(wanted)
                || is_implementations_section(name)
                || self.discarded.contains(&(file_index, section.index()))
            {
                continue;
            }
            let align = section.align().max(1);
            if !align.is_power_of_two() {
                return Err(ProgramLinkError::Parse(format!(
                    "section `{name}` of input {file_index} has alignment {align}, which is \
                         not a power of two"
                )));
            }
            // The writable segment starts on a page, so it can honour no stricter alignment.
            if align > self.page {
                return Err(ProgramLinkError::Unsupported(format!(
                    "section `{name}` of input {file_index} asks for {align:#x}-byte \
                         alignment; krusty's linker aligns to at most the target's maximum page \
                         size, {:#x} bytes",
                    self.page
                )));
            }
            // A section with file bytes is sized by the bytes actually present, so the output
            // is never allocated from a size the input merely claims.
            let size = if wanted == Placement::Bss {
                section.size()
            } else {
                section.data().map_err(parse_error)?.len() as u64
            };
            cursor = align_up(cursor, align);
            let (vaddr, file_offset) = locate(cursor);
            self.placed.insert(
                (file_index, section.index()),
                Placed {
                    vaddr,
                    file_offset,
                    size,
                },
            );
            cursor = cursor
                .checked_add(size)
                .filter(|end| *end <= IMAGE_LIMIT)
                .ok_or_else(|| {
                    ProgramLinkError::Unsupported(format!(
                        "section `{name}` of input {file_index} takes the program past the \
                             4 GiB its code model can address"
                    ))
                })?;
        }
        Ok(cursor)
    }
}

/// The sections of every COMDAT group whose signature an earlier input's group already carries.
///
/// A group stands for one definition every input that needs it emits alike, such as a static
/// reflection object; the first input's group is kept, as GNU ld and `ld.lld` keep it, and every
/// later one is left out whole, so its symbols and relocations are as if never emitted.
fn discarded_groups(files: &[Elf]) -> Result<HashSet<(usize, SectionIndex)>, ProgramLinkError> {
    let mut kept = HashSet::default();
    let mut discarded = HashSet::default();
    for (file_index, file) in files.iter().enumerate() {
        for group in file.comdats() {
            let signature = group.name().map_err(parse_error)?;
            if !kept.insert(signature.to_string()) {
                discarded.extend(group.sections().map(|section| (file_index, section)));
            }
        }
    }
    Ok(discarded)
}

/// `value` rounded up to `align`, a power of two no larger than the maximum page size; `value` is at most
/// `IMAGE_LIMIT`, so this cannot overflow.
fn align_up(value: u64, align: u64) -> u64 {
    (value + align - 1) & !(align - 1)
}

/// Every symbol's address: globals by name, locals by `(input, symbol index)`.
///
/// Globals are never entered as locals, so a weak definition does not capture its own object's
/// references when another object supplies the strong one: every reference to a global name,
/// wherever it is, resolves through the same table.
thread_local! { static PROBE_LOCALS: std::cell::RefCell<Vec<(u64, String)>> = const { std::cell::RefCell::new(Vec::new()) }; }

struct Symbols {
    strong: HashMap<String, u64>,
    weak: HashMap<String, u64>,
    locals: HashMap<(usize, SymbolIndex), u64>,
}

impl Symbols {
    fn new(files: &[Elf], layout: &Layout) -> Result<Self, ProgramLinkError> {
        let mut symbols = Self {
            strong: HashMap::default(),
            weak: HashMap::default(),
            locals: HashMap::default(),
        };
        for (file_index, file) in files.iter().enumerate() {
            for symbol in file.symbols() {
                let address = match symbol.section() {
                    // References, and `STT_FILE` entries: nothing to define.
                    SymbolSection::Undefined | SymbolSection::None => continue,
                    _ if symbol.kind() == SymbolKind::Tls => {
                        return Err(thread_local(symbol_name(&symbol)?))
                    }
                    SymbolSection::Absolute => symbol.address(),
                    SymbolSection::Common => {
                        return Err(ProgramLinkError::Unsupported(format!(
                            "`{}` is a common symbol (a tentative C definition), which krusty's \
                             linker does not allocate; compile with -fno-common",
                            symbol_name(&symbol)?
                        )))
                    }
                    SymbolSection::Section(index) => {
                        let Some(place) = layout.placed.get(&(file_index, index)) else {
                            // A folded group's copy: the input that kept the group defines it.
                            if symbol.is_local() || layout.discarded.contains(&(file_index, index))
                            {
                                continue; // debug info, notes: nothing at run time refers to it
                            }
                            return Err(ProgramLinkError::Unsupported(format!(
                                "`{}` is defined in a section that is not loaded at run time",
                                symbol_name(&symbol)?
                            )));
                        };
                        if symbol.address() > place.size {
                            return Err(ProgramLinkError::Parse(format!(
                                "`{}` of input {file_index} lies past the end of its section",
                                symbol_name(&symbol)?
                            )));
                        }
                        place.vaddr + symbol.address()
                    }
                    _ => {
                        return Err(ProgramLinkError::Parse(format!(
                            "`{}` of input {file_index} names a section that cannot be read",
                            symbol_name(&symbol)?
                        )))
                    }
                };
                if symbol.is_local() {
                    if let Ok(n) = symbol_name(&symbol) { if !n.is_empty() { PROBE_LOCALS.with(|l| l.borrow_mut().push((address, n.to_string()))); } }
                    symbols.locals.insert((file_index, symbol.index()), address);
                    continue;
                }
                let name = symbol_name(&symbol)?.to_string();
                if symbol.is_weak() {
                    symbols.weak.entry(name).or_insert(address);
                } else if symbols.strong.insert(name.clone(), address).is_some() {
                    return Err(ProgramLinkError::DuplicateSymbol(name));
                }
            }
        }
        symbols.define_associated_object_bounds(files, layout)?;
        Ok(symbols)
    }

    /// `__start_kt_associated` and `__stop_kt_associated`: the first byte of the associated-object
    /// rows of every input and the byte after the last. With no rows they are one address, so the
    /// runtime's scan is empty.
    fn define_associated_object_bounds(
        &mut self,
        files: &[Elf],
        layout: &Layout,
    ) -> Result<(), ProgramLinkError> {
        let mut start = u64::MAX;
        let mut stop = 0;
        for (file_index, file) in files.iter().enumerate() {
            for section in file.sections() {
                if section.name() != Ok(ASSOCIATED_OBJECTS_SECTION) {
                    continue;
                }
                if let Some(place) = layout.placed.get(&(file_index, section.index())) {
                    start = start.min(place.vaddr);
                    stop = stop.max(place.vaddr + place.size);
                }
            }
        }
        if start > stop {
            (start, stop) = (BASE, BASE);
        }
        for (name, address) in [(SECTION_START, start), (SECTION_STOP, stop)] {
            if self.strong.insert(name.to_string(), address).is_some() {
                return Err(ProgramLinkError::DuplicateSymbol(name.to_string()));
            }
        }
        Ok(())
    }

    /// A global name's address: the strong definition, else the first weak one.
    fn global(&self, name: &str) -> Option<u64> {
        self.strong
            .get(name)
            .or_else(|| self.weak.get(name))
            .copied()
    }

    /// The value `S` of symbol `index` of input `file_index`, as a relocation sees it.
    fn resolve(
        &self,
        file_index: usize,
        file: &Elf,
        index: SymbolIndex,
    ) -> Result<u64, ProgramLinkError> {
        if let Some(address) = self.locals.get(&(file_index, index)) {
            return Ok(*address);
        }
        let symbol = file.symbol_by_index(index).map_err(parse_error)?;
        let name = symbol_name(&symbol)?;
        if symbol.kind() == SymbolKind::Tls {
            return Err(thread_local(name));
        }
        if symbol.is_local() {
            return Err(ProgramLinkError::Unsupported(format!(
                "a relocation in input {file_index} refers to local `{name}`, which has no place \
                 in the executable"
            )));
        }
        if let Some(address) = self.global(name) {
            return Ok(address);
        }
        // An undefined weak reference with no definition anywhere is null, as the ELF gABI says.
        if symbol.is_weak() && symbol.is_undefined() {
            return Ok(0);
        }
        Err(ProgramLinkError::UndefinedSymbol(name.to_string()))
    }
}

/// The sections the program entry reaches, computed on first use.
fn reachable_from_entry<'a>(
    files: &[Elf],
    reached: &'a mut Option<HashSet<(usize, SectionIndex)>>,
) -> Result<&'a HashSet<(usize, SectionIndex)>, ProgramLinkError> {
    if reached.is_none() {
        *reached = Some(reachability::reachable_sections(files, "_start")?);
    }
    Ok(reached.as_ref().expect("computed above"))
}

fn thread_local(name: &str) -> ProgramLinkError {
    ProgramLinkError::Unsupported(format!(
        "`{name}` is thread-local, and krusty's linker does not support thread-local storage"
    ))
}

/// Link `inputs` into a static executable: no shared library is consulted.
/// The symbols the objects reference without defining: what a link must still find elsewhere.
pub fn undefined_symbols(
    objects: &[&[u8]],
    arch: Arch,
) -> Result<HashSet<String>, ProgramLinkError> {
    let mut undefined = HashSet::default();
    let mut defined = HashSet::default();
    for (index, bytes) in objects.iter().enumerate() {
        let file = parse(&format!("program object {index}"), bytes, arch)?;
        for symbol in file.symbols() {
            if symbol.is_local() || symbol.name().map_or(true, str::is_empty) {
                continue;
            }
            let name = symbol_name(&symbol)?.to_string();
            if symbol.is_undefined() {
                undefined.insert(name);
            } else {
                defined.insert(name);
            }
        }
    }
    undefined.retain(|name| !defined.contains(name));
    Ok(undefined)
}

#[cfg(test)]
pub(super) fn link_static(
    inputs: &[&[u8]],
    target: NativeTarget,
) -> Result<Vec<u8>, ProgramLinkError> {
    link(inputs, &[], target)
}

/// Link `inputs` into an executable, importing from `libraries` whatever the inputs reference and
/// do not define. When nothing is imported the image is exactly the static one.
pub(super) fn link(
    inputs: &[&[u8]],
    libraries: &[ImportLibrary],
    target: NativeTarget,
) -> Result<Vec<u8>, ProgramLinkError> {
    link_with(inputs, libraries, target, symbol_table::requested())
}

/// [`link`], with the choice of appending a symbol table made by the caller.
fn link_with(
    inputs: &[&[u8]],
    libraries: &[ImportLibrary],
    target: NativeTarget,
    symbol_table: bool,
) -> Result<Vec<u8>, ProgramLinkError> {
    let files = inputs
        .iter()
        .enumerate()
        .map(|(index, bytes)| parse(&format!("input {index}"), bytes, target.arch))
        .collect::<Result<Vec<_>, _>>()?;
    let e_flags = abi::output_flags(target.arch, &files)?;
    let imports = Imports::collect(&files, libraries)?;
    let mut interface_stubs = InterfaceStubs::collect(&files, target.arch)?;
    dynamic::refuse_clone_threads(&files, &imports, "_start")?;
    let tables = (!imports.is_empty()).then(|| Tables::new(&imports, target));
    let phdr_count = match tables {
        None => STATIC_PHDR_COUNT,
        Some(_) => DYNAMIC_PHDR_COUNT,
    };
    let headers = EHDR_SIZE + PHDR_SIZE * phdr_count;
    let tables_at = align_up(headers, 8);
    let reserve = match &tables {
        None => Reserve {
            headers,
            stubs: 0,
            interface_stubs: interface_stubs.size(),
            interface_tables: interface_stubs.tables().size(),
            writable: 0,
        },
        Some(tables) => Reserve {
            headers: tables_at + tables.read_only_size(),
            stubs: tables.stubs_size(),
            interface_stubs: interface_stubs.size(),
            interface_tables: interface_stubs.tables().size(),
            writable: tables.writable_size(),
        },
    };
    let layout = Layout::new(&files, target.arch.max_page_size(), reserve)?;
    let mut symbols = Symbols::new(&files, &layout)?;
    let placement = tables.as_ref().map(|_| dynamic::Placement {
        tables_vaddr: BASE + tables_at,
        tables_offset: tables_at,
        stubs_vaddr: BASE + layout.stubs_at,
        stubs_offset: layout.stubs_at,
        writable_vaddr: layout.data_vaddr_start,
        writable_offset: layout.data_file_start,
    });
    if let (Some(tables), Some(placement)) = (&tables, &placement) {
        for (index, import) in imports.functions.iter().enumerate() {
            symbols
                .strong
                .insert(import.name.clone(), tables.stub(placement, index));
        }
    }
    let recorded = |symbols: &Symbols, target: &Target| match target {
        Target::Global(name) => symbols
            .global(name)
            .ok_or_else(|| ProgramLinkError::UndefinedSymbol(name.clone())),
        Target::Local(file_index, index) => symbols
            .locals
            .get(&(*file_index, *index))
            .copied()
            .ok_or_else(|| {
                ProgramLinkError::Unsupported(format!(
                    "an interface implementation of input {file_index} is not loaded"
                ))
            }),
    };
    let bound = interface_stubs.decide(BASE + layout.interface_stubs_at, |target| {
        recorded(&symbols, target)
    })?;
    symbols.strong.extend(bound);
    if let Ok(path) = std::env::var("KRUSTY_LINK_MAP") {
        let mut rows: Vec<(u64, &String)> = symbols
            .strong
            .iter()
            .chain(symbols.weak.iter())
            .map(|(name, address)| (*address, name))
            .collect();
        let locals: Vec<(u64, String)> = PROBE_LOCALS.with(|l| l.borrow().clone());
        let mut text: String = locals.iter().map(|(a, n)| format!("{a:x} {n}\n")).collect();
        rows.sort();
        text.extend(rows.iter().map(|(a, n)| format!("{a:x} {n}\n")));
        let _ = std::fs::write(path, text);
    }
    let entry = symbols
        .global("_start")
        .ok_or_else(|| ProgramLinkError::UndefinedSymbol("_start".into()))?;

    // ---- build the image ---------------------------------------------------------------------
    let mut image = vec![0u8; (layout.data_file_start + layout.data_file_size) as usize];
    for (file_index, file) in files.iter().enumerate() {
        for section in file.sections() {
            let Some(Placed {
                file_offset: Some(start),
                ..
            }) = layout.placed.get(&(file_index, section.index()))
            else {
                continue;
            };
            let data = section.data().map_err(parse_error)?;
            let start = *start as usize;
            image[start..start + data.len()].copy_from_slice(data);
        }
    }

    let stubs_at = layout.interface_stubs_at as usize;
    let filler = match target.arch {
        Arch::X86_64 => 0xcc, // int3
        Arch::Aarch64 | Arch::Riscv64 => 0,
    };
    image[stubs_at..stubs_at + interface_stubs.size() as usize].fill(filler);
    interface_stubs.write(
        &mut image,
        layout.interface_stubs_at,
        BASE + layout.interface_stubs_at,
        target.arch,
    )?;

    // ---- apply relocations -------------------------------------------------------------------
    let mut reached = None;
    // Gathered first, then applied per architecture: RISC-V's `PCREL_LO12` needs the result of the
    // `PCREL_HI20` it is paired with, which may sit anywhere in the same object.
    for (file_index, file) in files.iter().enumerate() {
        let mut relocations = Vec::new();
        for section in file.sections() {
            let Some(place) = layout.placed.get(&(file_index, section.index())).copied() else {
                continue;
            };
            let name = section.name().unwrap_or("?");
            for (offset, relocation) in section.relocations() {
                let Some(file_offset) = place.file_offset else {
                    return Err(ProgramLinkError::Parse(format!(
                        "input {file_index} relocates `{name}`, which has no bytes to patch"
                    )));
                };
                if offset > place.size {
                    return Err(ProgramLinkError::Parse(format!(
                        "input {file_index}: a relocation at {offset:#x} is past the end of \
                         `{name}` ({:#x} bytes)",
                        place.size
                    )));
                }
                let s = match relocation.target() {
                    RelocationTarget::Symbol(index) => {
                        match symbols.resolve(file_index, file, index) {
                            Ok(address) => address,
                            // A section the entry cannot reach may name a symbol nothing defines
                            // (an archive member that needs a C library function the program never
                            // calls); it never runs, so the reference is left null.
                            Err(ProgramLinkError::UndefinedSymbol(_))
                                if !reachable_from_entry(&files, &mut reached)?
                                    .contains(&(file_index, section.index())) =>
                            {
                                0
                            }
                            Err(error) => return Err(error),
                        }
                    }
                    RelocationTarget::Section(index) => layout
                        .placed
                        .get(&(file_index, index))
                        .map(|placed| placed.vaddr)
                        .ok_or_else(|| {
                            ProgramLinkError::Unsupported(
                                "relocation against a section that is not loaded".into(),
                            )
                        })?,
                    RelocationTarget::Absolute => 0,
                    _ => {
                        return Err(ProgramLinkError::Unsupported(
                            "relocation target kind".into(),
                        ))
                    }
                };
                let RelocationFlags::Elf { r_type } = relocation.flags() else {
                    return Err(ProgramLinkError::Unsupported("non-ELF relocation".into()));
                };
                relocations.push(Reloc {
                    r_type: r_type.0,
                    site: (file_offset + offset) as usize,
                    section_end: (file_offset + place.size) as usize,
                    p: place.vaddr + offset,
                    s,
                    // Exact: `parse` refused every table but `RELA`, whose entries carry it.
                    a: relocation.addend(),
                });
            }
        }
        relocate(target.arch, &mut image, &relocations)?;
    }
    interface_stubs.tables().write(
        &mut image,
        layout.interface_tables_at,
        BASE + layout.interface_tables_at,
        |target| recorded(&symbols, target),
        |address| layout.file_offset(address),
    )?;

    let mut program_headers = Vec::with_capacity(phdr_count as usize);
    let text = ProgramHeader::load(0x5, 0, BASE, layout.text_end, layout.text_end, layout.page);
    let data = ProgramHeader::load(
        0x6,
        layout.data_file_start,
        layout.data_vaddr_start,
        layout.data_file_size,
        layout.data_mem_size,
        layout.page,
    );
    match (&tables, &placement) {
        (Some(tables), Some(placement)) => {
            tables.write(&mut image, placement)?;
            let table = PHDR_SIZE * phdr_count;
            program_headers.extend([
                ProgramHeader::other(PT_PHDR, 0x4, EHDR_SIZE, BASE + EHDR_SIZE, table, 8),
                ProgramHeader::other(
                    PT_INTERP,
                    0x4,
                    tables_at,
                    BASE + tables_at,
                    tables.interpreter_len(),
                    1,
                ),
                text,
                data,
                ProgramHeader::other(
                    PT_DYNAMIC,
                    0x6,
                    placement.writable_offset,
                    placement.writable_vaddr,
                    tables.dynamic_size(),
                    8,
                ),
                ProgramHeader::other(PT_GNU_STACK, 0x6, 0, 0, 0, 16),
            ]);
        }
        _ => program_headers.extend([text, data]),
    }
    write_headers(&mut image, target.arch, e_flags, entry, &program_headers);
    if symbol_table {
        symbol_table::append(&mut image, &files, &layout, &program_headers)?;
    }
    Ok(image)
}

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const PT_PHDR: u32 = 6;
const PT_GNU_STACK: u32 = 0x6474_e551;

/// One program header, as written.
struct ProgramHeader {
    p_type: u32,
    p_flags: u32,
    offset: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
    align: u64,
}

impl ProgramHeader {
    fn load(flags: u32, offset: u64, vaddr: u64, filesz: u64, memsz: u64, align: u64) -> Self {
        Self {
            p_type: PT_LOAD,
            p_flags: flags,
            offset,
            vaddr,
            filesz,
            memsz,
            align,
        }
    }

    /// A header describing bytes of a loaded segment, as large in memory as in the file.
    fn other(p_type: u32, flags: u32, offset: u64, vaddr: u64, size: u64, align: u64) -> Self {
        Self {
            p_type,
            p_flags: flags,
            offset,
            vaddr,
            filesz: size,
            memsz: size,
            align,
        }
    }
}

/// Write the ELF header and `program_headers` over the start of the image, which the layout left
/// free for them. `flags` is the `e_flags` the inputs' ABIs merge to ([`abi::output_flags`]).
fn write_headers(
    image: &mut [u8],
    arch: Arch,
    flags: u32,
    entry: u64,
    program_headers: &[ProgramHeader],
) {
    let count = program_headers.len() as u64;
    let mut h = Vec::with_capacity((EHDR_SIZE + PHDR_SIZE * count) as usize);
    h.extend_from_slice(b"\x7fELF");
    h.extend_from_slice(&[2, 1, 1, 0]); // 64-bit, little-endian, ELF version 1, System V ABI
    h.extend_from_slice(&[0; 8]);
    h.extend_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    h.extend_from_slice(&arch.elf_machine().to_le_bytes());
    h.extend_from_slice(&1u32.to_le_bytes()); // e_version
    h.extend_from_slice(&entry.to_le_bytes());
    h.extend_from_slice(&EHDR_SIZE.to_le_bytes()); // e_phoff
    h.extend_from_slice(&0u64.to_le_bytes()); // e_shoff: no section headers
    h.extend_from_slice(&flags.to_le_bytes());
    h.extend_from_slice(&(EHDR_SIZE as u16).to_le_bytes());
    h.extend_from_slice(&(PHDR_SIZE as u16).to_le_bytes());
    h.extend_from_slice(&(count as u16).to_le_bytes());
    h.extend_from_slice(&64u16.to_le_bytes()); // e_shentsize
    h.extend_from_slice(&0u16.to_le_bytes()); // e_shnum
    h.extend_from_slice(&0u16.to_le_bytes()); // e_shstrndx
    debug_assert_eq!(h.len(), EHDR_SIZE as usize);
    for header in program_headers {
        h.extend_from_slice(&header.p_type.to_le_bytes());
        h.extend_from_slice(&header.p_flags.to_le_bytes());
        h.extend_from_slice(&header.offset.to_le_bytes());
        h.extend_from_slice(&header.vaddr.to_le_bytes());
        h.extend_from_slice(&header.vaddr.to_le_bytes()); // p_paddr
        h.extend_from_slice(&header.filesz.to_le_bytes());
        h.extend_from_slice(&header.memsz.to_le_bytes());
        h.extend_from_slice(&header.align.to_le_bytes());
    }
    image[..h.len()].copy_from_slice(&h);
}

#[cfg(test)]
mod tests {
    use object::write::{Symbol, SymbolSection};
    use object::{Architecture, Endianness, SectionKind, SymbolFlags, SymbolKind, SymbolScope};

    use super::super::fixture::{
        assert_link_error, link, linked, linux, x86_64_start, Image, Obj, ProgramHeader, TEXT,
    };
    use super::*;

    // ---- layout ------------------------------------------------------------------------------------

    /// The two `PT_LOAD` headers of a program whose code and read-only data end at `text_end`,
    /// whose writable segment starts at file offset `data_offset` and holds 0x10 bytes of `.data`
    /// then 0x20 of `.bss`, and whose segments are aligned to `align`.
    fn two_segments(text_end: u64, data_offset: u64, align: u64) -> Vec<ProgramHeader> {
        vec![
            ProgramHeader {
                p_type: 1,  // PT_LOAD
                p_flags: 5, // R+X
                p_offset: 0,
                p_vaddr: 0x40_0000,
                p_paddr: 0x40_0000,
                p_filesz: text_end,
                p_memsz: text_end,
                p_align: align,
            },
            ProgramHeader {
                p_type: 1,  // PT_LOAD
                p_flags: 6, // R+W
                p_offset: data_offset,
                p_vaddr: 0x40_0000 + data_offset,
                p_paddr: 0x40_0000 + data_offset,
                p_filesz: 0x10,
                p_memsz: 0x30,
                p_align: align,
            },
        ]
    }

    /// Each target's program headers, exactly. The executable segment is mapped from file offset
    /// 0 at the base; the writable one starts on the next multiple of the architecture's maximum
    /// page size, in the file and in memory, and both are aligned to it. On AArch64 that is 64 KiB,
    /// so a kernel built for 64 KiB pages maps the writable segment on a page of its own instead
    /// of over the code's last page, which starting it at 0x401000 would do.
    #[test]
    fn the_segments_are_laid_out_for_each_architecture_s_largest_page() {
        for target in NativeTarget::ALL {
            let (ret, expected) = match target.arch {
                Arch::X86_64 => (
                    vec![0xc3, 0x90, 0x90, 0x90],
                    two_segments(0xc0, 0x1000, 0x1000),
                ),
                Arch::Aarch64 => (
                    0xd65f_03c0u32.to_le_bytes().to_vec(),
                    two_segments(0xc0, 0x1_0000, 0x1_0000),
                ),
                Arch::Riscv64 => (
                    0x0000_8067u32.to_le_bytes().to_vec(),
                    two_segments(0xc0, 0x1000, 0x1000),
                ),
            };
            let mut object = Obj::new(target.arch);
            let text = object.section(".text", SectionKind::Text, &ret, 4);
            object.section(".rodata", SectionKind::ReadOnlyData, &[1; 12], 4);
            object.section(".data", SectionKind::Data, &[2; 16], 8);
            object.uninitialized(".bss", SectionKind::UninitializedData, 32, 8);
            object.define("_start", text, 0);
            let bytes = link_static(&[&object.bytes()], *target)
                .unwrap_or_else(|error| panic!("{target}: {error}"));
            let image = Image(&bytes);
            assert_eq!(image.program_headers(), expected, "{target}");
            // The file ends with the writable segment's bytes: `.bss` takes none.
            assert_eq!(bytes.len() as u64, expected[1].p_offset + 0x10, "{target}");
            assert_eq!(image.bytes(expected[1].p_vaddr, 16), [2; 16], "{target}");
        }
    }

    /// A section may ask for alignment up to the target's maximum page size, the most the writable
    /// segment's start can honour: 64 KiB on AArch64, 4 KiB on x86_64.
    #[test]
    fn a_section_may_be_aligned_to_at_most_the_target_s_largest_page() {
        let mut object = Obj::new(Arch::Aarch64);
        let text = object.text_words(&[0xd65f_03c0]);
        object.define("_start", text, 0);
        let data = object.section(".data", SectionKind::Data, &[7; 8], 0x1_0000);
        object.define("aligned", data, 0);
        let bytes = linked(Arch::Aarch64, &[&object]);
        assert_eq!(Image(&bytes).u64(0x41_0000), 0x0707_0707_0707_0707);

        let (mut object, _) = x86_64_start(&[0xc3]);
        object.section(".data", SectionKind::Data, &[7; 8], 0x1_0000);
        assert_link_error(
            link(Arch::X86_64, &[&object]),
            ProgramLinkError::Unsupported(
                "section `.data` of input 0 asks for 0x10000-byte alignment; krusty's linker \
                 aligns to at most the target's maximum page size, 0x1000 bytes"
                    .to_string(),
            ),
        );
    }

    /// A requested symbol table names every function at the address the program was linked to,
    /// and leaves the loaded image exactly as the one linked without it.
    #[test]
    fn a_requested_symbol_table_names_functions_without_moving_the_image() {
        use object::read::{Object as _, ObjectSection as _, ObjectSymbol as _};
        let (mut object, text) = x86_64_start(&[0x90, 0xc3]);
        object.define("helper", text, 1);
        object.local("private_helper", text, 1);
        let target = linux(Arch::X86_64);
        let plain = link_static(&[&object.bytes()], target).unwrap();
        let with_table = link_with(&[&object.bytes()], &[], target, true).unwrap();

        let loaded = plain.len();
        // Only the ELF header's section-header fields differ; every loaded byte after it is the same.
        assert!(
            with_table[EHDR_SIZE as usize..loaded] == plain[EHDR_SIZE as usize..],
            "the loaded image moved"
        );
        let file = object::File::parse(&*with_table).unwrap();
        let address_of = |name: &str| {
            file.symbols()
                .find(|symbol| symbol.name() == Ok(name))
                .unwrap_or_else(|| panic!("`{name}` is in the table"))
                .address()
        };
        let start = address_of("_start");
        assert_eq!(address_of("helper"), start + 1);
        assert_eq!(address_of("private_helper"), start + 1);
        // A function belongs to the executable segment's section, which is what lets a debugger
        // treat it as code rather than as an absolute address.
        let helper = file
            .symbols()
            .find(|symbol| symbol.name() == Ok("helper"))
            .unwrap();
        let section = file
            .section_by_index(helper.section_index().unwrap())
            .unwrap();
        assert_eq!(section.name(), Ok(".text"));
    }

    /// A symbol in the writable segment's memory past its file contents belongs to a `.bss` section
    /// that is large enough to hold it.
    #[test]
    fn a_requested_symbol_table_puts_a_bss_symbol_in_a_bss_section() {
        use object::read::{Object as _, ObjectSection as _, ObjectSymbol as _};
        let (mut object, _) = x86_64_start(&[0xc3]);
        let bss = object.uninitialized(".bss", SectionKind::UninitializedData, 16, 8);
        object.define("counter", bss, 8);
        let bytes = link_with(&[&object.bytes()], &[], linux(Arch::X86_64), true).unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        let counter = file
            .symbols()
            .find(|symbol| symbol.name() == Ok("counter"))
            .expect("`counter` is in the table");
        let section = file
            .section_by_index(counter.section_index().unwrap())
            .unwrap();
        assert_eq!(section.name(), Ok(".bss"));
        assert!(counter.address() < section.address() + section.size());
    }

    // ---- malformed input is an error, never a panic or a stray write -----------------------------

    fn parse_error(what: &str) -> ProgramLinkError {
        ProgramLinkError::Parse(what.to_string())
    }

    #[test]
    fn an_input_that_is_not_an_object_is_a_parse_error() {
        let garbage: &[u8] = b"not an object file at all";
        assert_link_error(
            link_static(&[garbage], linux(Arch::X86_64)),
            parse_error("input 0 is not an ELF object"),
        );
    }

    #[test]
    fn a_relocation_far_outside_its_section_is_a_parse_error() {
        let (mut object, text) = x86_64_start(&[0xc3]);
        let start = object.define("start_again", text, 0);
        object.reloc(text, 0xff_ffff, start, 0, 2);
        assert_link_error(
            link(Arch::X86_64, &[&object]),
            parse_error("input 0: a relocation at 0xffffff is past the end of `.text` (0x1 bytes)"),
        );
    }

    /// A field that starts inside its section but ends past it would otherwise overwrite whatever
    /// the next input's section is.
    #[test]
    fn a_relocation_that_overruns_its_section_is_a_parse_error() {
        let (mut object, text) = x86_64_start(&[0x90, 0x90, 0x90, 0x90]);
        let start = object.define("start_again", text, 0);
        object.reloc(text, 2, start, 0, 2);
        let (neighbour, _) = {
            let mut neighbour = Obj::new(Arch::X86_64);
            let text = neighbour.section(".text", SectionKind::Text, &[0xc3; 4], 1);
            neighbour.define("next", text, 0);
            (neighbour, text)
        };
        assert_link_error(
            link(Arch::X86_64, &[&object, &neighbour]),
            parse_error("relocation type 2 at 0x4000b2 reaches past the end of its section"),
        );
    }

    /// `.bss` has no bytes in the file, so there is nothing a relocation in it could patch.
    #[test]
    fn a_relocation_in_bss_is_a_parse_error() {
        let (mut object, _) = x86_64_start(&[0xc3]);
        let bss = object.uninitialized(".bss", SectionKind::UninitializedData, 16, 8);
        let var = object.define("var", bss, 0);
        object.reloc(bss, 0, var, 0, 1);
        assert_link_error(
            link(Arch::X86_64, &[&object]),
            parse_error("input 0 relocates `.bss`, which has no bytes to patch"),
        );
    }

    #[test]
    fn a_symbol_past_the_end_of_its_section_is_a_parse_error() {
        let (mut object, text) = x86_64_start(&[0xe8, 0, 0, 0, 0]);
        let beyond = object.define("beyond", text, 0x1000);
        object.reloc(text, 1, beyond, -4, 4);
        assert_link_error(
            link(Arch::X86_64, &[&object]),
            parse_error("`beyond` of input 0 lies past the end of its section"),
        );
    }

    // ---- relocation tables ---------------------------------------------------------------------------

    /// An object whose `.data` holds `S + 8` for `_start`, by each architecture's 64-bit absolute
    /// relocation, in a relocation table of type `sh_type`.
    fn absolute_reference(arch: Arch, sh_type: u32) -> Vec<u8> {
        let (ret, r_type) = match arch {
            Arch::X86_64 => (vec![0xc3, 0x90, 0x90, 0x90], 1), // R_X86_64_64
            Arch::Aarch64 => (0xd65f_03c0u32.to_le_bytes().to_vec(), 257), // R_AARCH64_ABS64
            Arch::Riscv64 => (0x0000_8067u32.to_le_bytes().to_vec(), 2), // R_RISCV_64
        };
        let mut object = Obj::new(arch);
        let text = object.section(".text", SectionKind::Text, &ret, 4);
        let data = object.section(".data", SectionKind::Data, &[0; 8], 8);
        let start = object.define("_start", text, 0);
        object.reloc(data, 0, start, 8, r_type);
        object.bytes_with_relocation_table(sh_type)
    }

    /// An `SHT_REL` table keeps each addend in the bytes it patches, which the linker does not
    /// read; `object` reports it as 0. The object is refused on every target rather than linked
    /// with the reference 8 bytes short.
    #[test]
    fn a_rel_relocation_table_is_refused() {
        for target in NativeTarget::ALL {
            let rel = absolute_reference(target.arch, 9);
            // The input is what the test says it is: a REL table whose one entry has no addend.
            let file = Elf::parse(rel.as_slice()).expect("the REL object parses");
            let data = file.section_by_name(".data").expect("`.data`");
            let relocations: Vec<_> = data.relocations().collect();
            assert_eq!(relocations.len(), 1, "{target}");
            assert_eq!(relocations[0].0, 0, "{target}");
            assert!(relocations[0].1.has_implicit_addend(), "{target}");
            assert_eq!(relocations[0].1.addend(), 0, "{target}");

            let error = link_static(&[&rel], *target).expect_err("a REL table is refused");
            assert_eq!(
                error,
                ProgramLinkError::UnsupportedRelocationTable {
                    input: "input 0".to_string(),
                    section: ".data".to_string(),
                    table: RelocationTable::Rel,
                },
                "{target}"
            );
            assert_eq!(
                error.to_string(),
                "input 0 relocates `.data` with SHT_REL relocations, whose addends are implicit \
                 in the bytes they patch; krusty's linker reads only SHT_RELA relocations, which \
                 the x86_64, AArch64 and RISC-V psABIs specify",
                "{target}"
            );
        }
    }

    /// `SHT_CREL` is refused the same way, whether or not its entries would carry addends.
    #[test]
    fn a_crel_relocation_table_is_refused() {
        for target in NativeTarget::ALL {
            let crel = absolute_reference(target.arch, 0x4000_0014);
            let error = link_static(&[&crel], *target).expect_err("a CREL table is refused");
            assert_eq!(
                error,
                ProgramLinkError::UnsupportedRelocationTable {
                    input: "input 0".to_string(),
                    section: ".data".to_string(),
                    table: RelocationTable::Crel,
                },
                "{target}"
            );
            assert_eq!(
                error.to_string(),
                "input 0 relocates `.data` with SHT_CREL (compact) relocations; krusty's linker \
                 reads only SHT_RELA relocations, which the x86_64, AArch64 and RISC-V psABIs \
                 specify",
                "{target}"
            );
        }
    }

    /// The same object with its `RELA` table as written links, with the addend applied: the
    /// refusals above are about the table, not the relocation.
    #[test]
    fn the_same_reference_in_a_rela_table_links() {
        for target in NativeTarget::ALL {
            let rela = absolute_reference(target.arch, 4);
            let bytes =
                link_static(&[&rela], *target).unwrap_or_else(|error| panic!("{target}: {error}"));
            let image = Image(&bytes);
            assert_eq!(image.u64(image.data()), TEXT + 8, "{target}");
        }
    }

    // ---- objects for another machine --------------------------------------------------------------

    fn foreign(what: &str) -> ProgramLinkError {
        ProgramLinkError::ForeignObject(what.to_string())
    }

    /// An x86_64 object handed to a riscv64 link is named as such — even one whose only
    /// relocation's number means something (else) on riscv64 too.
    #[test]
    fn an_object_for_another_machine_is_refused() {
        let (mut object, text) = x86_64_start(&[0; 8]);
        let start = object.define("start_again", text, 0);
        object.reloc(text, 0, start, 0, 1); // R_X86_64_64, which is R_RISCV_32 by number
        assert_link_error(
            link(Arch::Riscv64, &[&object]),
            foreign("input 0 is code for ELF machine 62, not Riscv64 (machine 243)"),
        );
    }

    #[test]
    fn a_32_bit_object_is_refused() {
        let mut object = Obj::of(Architecture::I386, Endianness::Little);
        let text = object.section(".text", SectionKind::Text, &[0xc3], 1);
        object.define("_start", text, 0);
        assert_link_error(
            link(Arch::X86_64, &[&object]),
            foreign("input 0 is a 32-bit ELF object; X86_64 links 64-bit ones"),
        );
    }

    #[test]
    fn a_big_endian_object_is_refused() {
        let mut object = Obj::of(Architecture::Aarch64, Endianness::Big);
        let text = object.section(".text", SectionKind::Text, &[0xd6, 0x5f, 0x03, 0xc0], 4);
        object.define("_start", text, 0);
        assert_link_error(
            link(Arch::Aarch64, &[&object]),
            foreign("input 0 is big-endian; Aarch64 is little-endian"),
        );
    }

    // ---- symbol binding and shapes ----------------------------------------------------------------

    /// A weak definition yields to a strong one from another object — for its own object's
    /// references too, so one name never runs two bodies.
    #[test]
    fn a_strong_definition_elsewhere_overrides_a_weak_one_everywhere() {
        #[rustfmt::skip]
        let (mut weak_side, text) = x86_64_start(&[
            0xe8, 0, 0, 0, 0,             // 0: _start: call foo
            0xc3,                         // 5: ret
            0xb8, 1, 0, 0, 0, 0xc3,       // 6: foo (weak): mov eax, 1; ret
        ]);
        let weak_foo = weak_side.define_weak("foo", text, 6);
        weak_side.reloc(text, 1, weak_foo, -4, 4);
        let mut strong_side = Obj::new(Arch::X86_64);
        let strong_text =
            strong_side.section(".text", SectionKind::Text, &[0xb8, 2, 0, 0, 0, 0xc3], 16);
        strong_side.define("foo", strong_text, 0);
        let bytes = linked(Arch::X86_64, &[&weak_side, &strong_side]);
        let image = Image(&bytes);
        // The strong `foo` is the second input's text, 16-aligned after the first's 12 bytes.
        let strong_foo = TEXT + 16;
        assert_eq!(image.bytes(strong_foo, 2), [0xb8, 2]);
        let call = image.u32(TEXT + 1) as i32 as i64;
        assert_eq!(TEXT as i64 + 5 + call, strong_foo as i64);
    }

    /// Two inputs emitting one COMDAT group keep the first's copy: the second's section takes no
    /// room, its symbol is not a second definition, and its own references reach the kept copy.
    #[test]
    fn a_comdat_group_an_earlier_input_carries_is_left_out() {
        let mut inputs = Vec::new();
        for value in [1u8, 2] {
            let mut object = if value == 1 {
                x86_64_start(&[0xc3]).0
            } else {
                Obj::new(Arch::X86_64)
            };
            let data = object.section(".data.rel.ro.shared", SectionKind::Data, &[value; 8], 8);
            let shared = object.define_weak("shared", data, 0);
            object.comdat(shared, data);
            let reference = object.section(".data", SectionKind::Data, &[0; 8], 8);
            object.reloc(reference, 0, shared, 0, object::elf::R_X86_64_64.0);
            inputs.push(object);
        }
        let bytes = linked(Arch::X86_64, &[&inputs[0], &inputs[1]]);
        let image = Image(&bytes);
        // Data: the first input's group, its reference, then the second's reference alone.
        let kept = 0x40_1000;
        assert_eq!(image.bytes(kept, 8), [1; 8]);
        assert_eq!(image.u64(kept + 8), kept);
        assert_eq!(image.u64(kept + 16), kept);
    }

    /// With no definition anywhere, a weak reference is zero (plus its addend), not an error.
    #[test]
    fn an_undefined_weak_reference_resolves_to_zero() {
        let (mut object, _) = x86_64_start(&[0xc3]);
        let data = object.section(".data", SectionKind::Data, &[0xff; 8], 8);
        let hook = object.undefined_weak("optional_hook");
        object.reloc(data, 0, hook, 5, 1);
        let bytes = linked(Arch::X86_64, &[&object]);
        assert_eq!(Image(&bytes).u64(0x40_1000), 5);
    }

    #[test]
    fn an_undefined_strong_reference_is_named() {
        let (mut object, text) = x86_64_start(&[0xe8, 0, 0, 0, 0]);
        let missing = object.undefined("missing");
        object.reloc(text, 1, missing, -4, 4);
        assert_link_error(
            link(Arch::X86_64, &[&object]),
            ProgramLinkError::UndefinedSymbol("missing".to_string()),
        );
    }

    #[test]
    fn two_strong_definitions_are_a_duplicate() {
        let (first, _) = x86_64_start(&[0xc3]);
        let (second, _) = x86_64_start(&[0xc3]);
        assert_link_error(
            link(Arch::X86_64, &[&first, &second]),
            ProgramLinkError::DuplicateSymbol("_start".to_string()),
        );
    }

    /// An `SHN_ABS` symbol's value is its address.
    #[test]
    fn an_absolute_symbol_resolves_to_its_value() {
        let (mut object, _) = x86_64_start(&[0xc3]);
        let data = object.section(".data", SectionKind::Data, &[0; 8], 8);
        let fixed = object.absolute("fixed", 0x1234);
        object.reloc(data, 0, fixed, 1, 1);
        let mut other = Obj::new(Arch::X86_64);
        let other_data = other.section(".data", SectionKind::Data, &[0; 8], 8);
        let fixed_elsewhere = other.undefined("fixed");
        other.reloc(other_data, 0, fixed_elsewhere, 0, 1);
        let bytes = linked(Arch::X86_64, &[&object, &other]);
        let image = Image(&bytes);
        assert_eq!(image.u64(0x40_1000), 0x1235);
        assert_eq!(image.u64(0x40_1008), 0x1234);
    }

    /// A symbol in an empty section (a zero-length array, a start/end marker) still has an address.
    #[test]
    fn a_symbol_in_an_empty_section_is_placed() {
        let (mut object, _) = x86_64_start(&[0xc3]);
        let data = object.section(".data", SectionKind::Data, &[0; 8], 8);
        let empty = object.section(".data.empty", SectionKind::Data, &[], 8);
        let marker = object.define("marker", empty, 0);
        object.reloc(data, 0, marker, 0, 1);
        let bytes = linked(Arch::X86_64, &[&object]);
        assert_eq!(Image(&bytes).u64(0x40_1000), 0x40_1008);
    }

    /// The associated-object rows of every input are laid end to end after the other data, and
    /// the two symbols the runtime scans between name exactly those rows.
    #[test]
    fn the_associated_object_rows_of_every_input_lie_between_the_start_and_stop_symbols() {
        let (mut first, _) = x86_64_start(&[0xc3]);
        let bounds = first.section(".data", SectionKind::Data, &[0; 16], 8);
        let start = first.undefined(SECTION_START);
        let stop = first.undefined(SECTION_STOP);
        first.reloc(bounds, 0, start, 0, 1);
        first.reloc(bounds, 8, stop, 0, 1);
        first.section(ASSOCIATED_OBJECTS_SECTION, SectionKind::Data, &[1; 24], 8);
        let mut second = Obj::new(Arch::X86_64);
        second.section(ASSOCIATED_OBJECTS_SECTION, SectionKind::Data, &[2; 24], 8);
        second.section(".data", SectionKind::Data, &[0; 8], 8);
        let bytes = linked(Arch::X86_64, &[&first, &second]);
        // `.data` of both inputs first, then the rows of the first input and the second.
        assert_eq!(Image(&bytes).u64(0x40_1000), 0x40_1018);
        assert_eq!(Image(&bytes).u64(0x40_1008), 0x40_1048);
    }

    /// The runtime writes its anchor row as `static const`, so the section arrives as read-only data
    /// from it and as plain data from codegen. Both lie between the symbols all the same.
    #[test]
    fn rows_written_as_read_only_data_lie_between_the_start_and_stop_symbols_too() {
        let (mut first, _) = x86_64_start(&[0xc3]);
        let bounds = first.section(".data", SectionKind::Data, &[0; 16], 8);
        let start = first.undefined(SECTION_START);
        let stop = first.undefined(SECTION_STOP);
        first.reloc(bounds, 0, start, 0, 1);
        first.reloc(bounds, 8, stop, 0, 1);
        first.section(
            ASSOCIATED_OBJECTS_SECTION,
            SectionKind::ReadOnlyDataWithRel,
            &[1; 24],
            8,
        );
        let mut second = Obj::new(Arch::X86_64);
        second.section(ASSOCIATED_OBJECTS_SECTION, SectionKind::Data, &[2; 24], 8);
        let bytes = linked(Arch::X86_64, &[&first, &second]);
        let (start, stop) = (Image(&bytes).u64(0x40_1000), Image(&bytes).u64(0x40_1008));
        assert_eq!(stop - start, 48, "both inputs' rows, side by side");
        assert!(
            start >= 0x40_1000,
            "in the writable segment, not the text one: {start:#x}"
        );
    }

    #[test]
    fn with_no_associated_object_rows_the_start_and_stop_symbols_are_one_address() {
        let (mut object, _) = x86_64_start(&[0xc3]);
        let bounds = object.section(".data", SectionKind::Data, &[0; 16], 8);
        let start = object.undefined(SECTION_START);
        let stop = object.undefined(SECTION_STOP);
        object.reloc(bounds, 0, start, 0, 1);
        object.reloc(bounds, 8, stop, 0, 1);
        let bytes = linked(Arch::X86_64, &[&object]);
        assert_eq!(Image(&bytes).u64(0x40_1000), Image(&bytes).u64(0x40_1008));
    }

    #[test]
    fn thread_local_storage_is_unsupported_not_undefined() {
        let (mut object, text) = x86_64_start(&[0x8b, 0x05, 0, 0, 0, 0]);
        let tbss = object.uninitialized(".tbss", SectionKind::UninitializedTls, 8, 8);
        let counter = object.symbol(Symbol {
            name: b"counter".to_vec(),
            value: 0,
            size: 8,
            kind: SymbolKind::Tls,
            scope: SymbolScope::Linkage,
            weak: false,
            section: SymbolSection::Section(tbss),
            flags: SymbolFlags::None,
        });
        object.reloc(text, 2, counter, -4, 2);
        assert_link_error(
            link(Arch::X86_64, &[&object]),
            ProgramLinkError::Unsupported(
                "thread-local storage (section `.tbss` of input 0) is not supported by krusty's linker"
                    .to_string(),
            ),
        );
    }

    #[test]
    fn a_common_symbol_is_unsupported_not_undefined() {
        let (mut object, text) = x86_64_start(&[0x8b, 0x05, 0, 0, 0, 0]);
        let tentative = object.common("tentative", 8, 8);
        object.reloc(text, 2, tentative, -4, 2);
        assert_link_error(
            link(Arch::X86_64, &[&object]),
            ProgramLinkError::Unsupported(
                "`tentative` is a common symbol (a tentative C definition), which krusty's linker \
                 does not allocate; compile with -fno-common"
                    .to_string(),
            ),
        );
    }
}

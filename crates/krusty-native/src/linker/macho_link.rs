//! Links ARM64 Mach-O program and runtime objects into a signed executable.

use std::collections::{BTreeMap, BTreeSet};

use object::macho;
use object::{RelocationTarget, SectionKind, SymbolSection};

use super::interface_records;
use super::interface_stubs::InterfaceStubs;
use super::{portable_interface_records, ProgramLinkError};
use crate::interface_calls::stub_number;
use crate::{Arch, NativeTarget, Os};

use super::macho_fixups::{build_fixups, FixupError};
use super::macho_image::{self, Layout, Sections, DATA_SEGMENT, IMAGE_BASE, TEXT_OFFSET};
use super::macho_input::{MachError, MachInput, MachRelocation};
use super::macho_relocation::{self, PatchError};

type SectionKey = (usize, usize);
const ENTRY: &str = "_kt_process_start";
const TEXT: usize = 0;
const READ_ONLY: usize = 1;
const DATA: usize = 2;

#[derive(Debug)]
pub(super) enum LinkError<'a> {
    Parse(MachError),
    DuplicateSymbol(&'a str),
    UndefinedSymbol(&'a str),
    UnsupportedSymbol(&'a str),
    InvalidReference,
    InvalidSection(&'a str, &'static str),
    InvalidEntry,
    InvalidFixup(FixupError),
    InvalidRelocation(PatchError),
    ImageOverflow,
    Interface(ProgramLinkError),
}

impl std::fmt::Display for LinkError<'_> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parse(error) => write!(out, "invalid Mach-O input ({error:?})"),
            Self::DuplicateSymbol(name) => write!(out, "duplicate Mach-O symbol `{name}`"),
            Self::UndefinedSymbol(name) => write!(out, "undefined Mach-O symbol `{name}`"),
            Self::UnsupportedSymbol(name) => write!(out, "unsupported Mach-O symbol `{name}`"),
            Self::InvalidReference => out.write_str("invalid Mach-O section or symbol reference"),
            Self::InvalidSection(name, reason) => {
                write!(out, "unsupported Mach-O section `{name}`: {reason}")
            }
            Self::InvalidEntry => out.write_str("Mach-O entry is outside executable code"),
            Self::InvalidFixup(error) => write!(out, "invalid dyld fixup ({error:?})"),
            Self::InvalidRelocation(error) => write!(out, "invalid Mach-O relocation ({error:?})"),
            Self::ImageOverflow => out.write_str("Mach-O image layout exceeds the address space"),
            Self::Interface(error) => error.fmt(out),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Target<'a> {
    Section(SectionKey, u64),
    Import(&'a str),
    Interface(&'a str),
}

struct References<'input, 'data> {
    inputs: &'input [MachInput<'data>],
    symbols: BTreeMap<&'data str, (Target<'data>, bool)>,
}

impl<'input, 'data> References<'input, 'data> {
    fn new(inputs: &'input [MachInput<'data>]) -> Result<Self, LinkError<'data>> {
        let mut symbols = BTreeMap::new();
        for (index, input) in inputs.iter().enumerate() {
            for symbol in input.symbols.values().filter(|symbol| symbol.global) {
                let SymbolSection::Section(section) = symbol.section else {
                    continue;
                };
                if let Some(name) = interface_name(symbol.name) {
                    return Err(LinkError::Interface(ProgramLinkError::DuplicateSymbol(
                        format!("{name} (an interface stub, which only the link defines)"),
                    )));
                }
                let definition = (
                    Target::Section((index, section.0), symbol.value),
                    symbol.weak,
                );
                match symbols.entry(symbol.name) {
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        slot.insert(definition);
                    }
                    std::collections::btree_map::Entry::Occupied(mut slot) => {
                        if !symbol.weak {
                            if !slot.get().1 {
                                return Err(LinkError::DuplicateSymbol(symbol.name));
                            }
                            slot.insert(definition);
                        }
                    }
                }
            }
        }
        Ok(Self { inputs, symbols })
    }

    fn target(
        &self,
        input: usize,
        relocation: &MachRelocation,
    ) -> Result<Target<'data>, LinkError<'data>> {
        match relocation.target {
            RelocationTarget::Symbol(index) => {
                let symbol = self.inputs[input]
                    .symbols
                    .get(&index.0)
                    .ok_or(LinkError::InvalidReference)?;
                if symbol.global {
                    if let Some(&(target, _)) = self.symbols.get(symbol.name) {
                        return Ok(target);
                    }
                }
                match symbol.section {
                    SymbolSection::Section(section) => {
                        Ok(Target::Section((input, section.0), symbol.value))
                    }
                    SymbolSection::Undefined if interface_name(symbol.name).is_some() => Ok(
                        Target::Interface(interface_name(symbol.name).expect("interface stub")),
                    ),
                    SymbolSection::Undefined if is_runtime_import(symbol.name) => {
                        Ok(Target::Import(symbol.name))
                    }
                    SymbolSection::Undefined => Err(LinkError::UndefinedSymbol(symbol.name)),
                    _ => Err(LinkError::UnsupportedSymbol(symbol.name)),
                }
            }
            RelocationTarget::Section(section) => Ok(Target::Section((input, section.0), 0)),
            _ => Err(LinkError::InvalidReference),
        }
    }

    fn recorded(
        &self,
        target: &interface_records::Target,
    ) -> Result<(SectionKey, u64), ProgramLinkError> {
        let missing = || {
            ProgramLinkError::Unsupported(format!(
                "invalid Mach-O interface record target {target:?}"
            ))
        };
        match target {
            interface_records::Target::Global(name) => {
                let raw = format!("_{name}");
                if let Some(&(Target::Section(section, offset), _)) = self.symbols.get(raw.as_str())
                {
                    Ok((section, offset))
                } else {
                    Err(missing())
                }
            }
            interface_records::Target::Local(file, index) => {
                let symbol = self.inputs[*file]
                    .symbols
                    .get(&index.0)
                    .ok_or_else(missing)?;
                if let SymbolSection::Section(section) = symbol.section {
                    Ok(((*file, section.0), symbol.value))
                } else {
                    Err(missing())
                }
            }
        }
    }

    fn section(
        &self,
        key: SectionKey,
    ) -> Result<&super::macho_input::MachSection<'data>, LinkError<'data>> {
        self.inputs[key.0]
            .sections
            .get(&key.1)
            .ok_or(LinkError::InvalidReference)
    }
}

fn interface_name(symbol: &str) -> Option<&str> {
    let name = symbol.strip_prefix('_')?;
    stub_number(name).map(|_| name)
}

fn is_runtime_import(symbol: &str) -> bool {
    matches!(
        symbol,
        "___error"
            | "__exit"
            | "___ulock_wait"
            | "___ulock_wake"
            | "_clock_gettime_nsec_np"
            | "_mmap"
            | "_munmap"
            | "_os_unfair_lock_lock"
            | "_os_unfair_lock_unlock"
            | "_pthread_create"
            | "_pthread_join"
            | "_pthread_threadid_np"
            | "_read"
            | "_write"
    )
}

fn got(kind: macho::RelocationType) -> bool {
    matches!(
        kind,
        macho::ARM64_RELOC_GOT_LOAD_PAGE21 | macho::ARM64_RELOC_GOT_LOAD_PAGEOFF12
    )
}

fn append<'data>(
    destination: &mut Vec<u8>,
    contents: &[u8],
    size: u64,
    align: u64,
) -> Result<usize, LinkError<'data>> {
    if contents.len() as u64 > size {
        return Err(LinkError::InvalidReference);
    }
    let aligned = (destination.len() as u64)
        .checked_next_multiple_of(align)
        .ok_or(LinkError::ImageOverflow)?;
    let end = aligned.checked_add(size).ok_or(LinkError::ImageOverflow)?;
    u32::try_from(end).map_err(|_| LinkError::ImageOverflow)?;
    destination.resize(aligned as usize, 0);
    destination.extend_from_slice(contents);
    destination.resize(end as usize, 0);
    Ok(aligned as usize)
}

pub(super) fn link<'data>(objects: &[&'data [u8]]) -> Result<Vec<u8>, LinkError<'data>> {
    let inputs = objects
        .iter()
        .map(|bytes| MachInput::parse(bytes))
        .collect::<Result<Vec<_>, _>>()
        .map_err(LinkError::Parse)?;
    let references = References::new(&inputs)?;
    let Some(&(Target::Section(entry_key, entry_offset), _)) = references.symbols.get(ENTRY) else {
        return Err(LinkError::UndefinedSymbol(ENTRY));
    };
    let entry = references.section(entry_key)?;
    if entry.kind != SectionKind::Text || entry_offset >= entry.size {
        return Err(LinkError::InvalidEntry);
    }

    let called = inputs
        .iter()
        .flat_map(|input| input.symbols.values())
        .filter_map(|symbol| {
            if symbol.section == SymbolSection::Undefined
                && !references.symbols.contains_key(symbol.name)
            {
                interface_name(symbol.name).map(str::to_string)
            } else {
                None
            }
        })
        .collect::<BTreeSet<_>>();
    let records = portable_interface_records::read_macho(&inputs).map_err(LinkError::Interface)?;
    let mut interface_stubs = InterfaceStubs::from_records(called, records, Arch::Aarch64)
        .map_err(LinkError::Interface)?;
    let mut pending = vec![entry_key];
    for target in interface_stubs.referenced_definitions() {
        pending.push(references.recorded(target).map_err(LinkError::Interface)?.0);
    }
    let mut retained = BTreeMap::new();
    let mut got_targets = BTreeSet::new();
    let mut stub_targets = BTreeSet::new();
    while let Some(key) = pending.pop() {
        if retained.contains_key(&key) {
            continue;
        }
        let section = references.section(key)?;
        let mut targets = Vec::new();
        for relocation in &section.relocations {
            let target = references.target(key.0, relocation)?;
            if let Target::Section(owner, _) = target {
                pending.push(owner);
            }
            if got(relocation.kind) {
                got_targets.insert(target);
            }
            if relocation.kind == macho::ARM64_RELOC_BRANCH26 && matches!(target, Target::Import(_))
            {
                stub_targets.insert(target);
                got_targets.insert(target);
            }
            targets.push(target);
        }
        retained.insert(key, targets);
    }

    let mut contents = [Vec::new(), Vec::new(), Vec::new()];
    let mut positions = BTreeMap::new();
    for &key in retained.keys() {
        let section = references.section(key)?;
        let has_pointer = section
            .relocations
            .iter()
            .any(|record| record.kind == macho::ARM64_RELOC_UNSIGNED);
        let group = match section.kind {
            SectionKind::Text if !has_pointer => TEXT,
            SectionKind::Text => {
                return Err(LinkError::InvalidSection(
                    section.name,
                    "absolute pointer in executable code",
                ))
            }
            SectionKind::Data
            | SectionKind::UninitializedData
            | SectionKind::ReadOnlyDataWithRel => DATA,
            SectionKind::ReadOnlyData | SectionKind::ReadOnlyString if has_pointer => DATA,
            SectionKind::ReadOnlyData | SectionKind::ReadOnlyString => READ_ONLY,
            _ => {
                return Err(LinkError::InvalidSection(
                    section.name,
                    "unsupported section type",
                ))
            }
        };
        let group_alignment = [TEXT_OFFSET as u64, 16, 0x4000][group];
        if !section.alignment.is_power_of_two() || section.alignment > group_alignment {
            return Err(LinkError::InvalidSection(
                section.name,
                "unsupported section alignment",
            ));
        }
        let offset = append(
            &mut contents[group],
            section.data,
            section.size,
            section.alignment,
        )?;
        positions.insert(key, (group, offset));
    }
    let mut slots = BTreeMap::new();
    for target in got_targets {
        slots.insert(target, append(&mut contents[DATA], &[], 8, 8)?);
    }
    let mut stubs = BTreeMap::new();
    let stub: Vec<_> = [0x90000010_u32, 0xf9400210, 0xd61f0200]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    for target in stub_targets {
        stubs.insert(target, append(&mut contents[TEXT], &stub, 12, 4)?);
    }
    let interface_code = append(&mut contents[TEXT], &[], interface_stubs.size(), 16)?;
    let tables = append(&mut contents[DATA], &[], interface_stubs.tables().size(), 8)?;
    let layout = Layout::new(
        contents[TEXT].len(),
        contents[READ_ONLY].len(),
        contents[DATA].len(),
    )
    .ok_or(LinkError::ImageOverflow)?;
    let bases = [TEXT_OFFSET, layout.read_only_offset, layout.data_offset];
    let section_address = |key, offset| {
        let (group, position) = positions[&key];
        if offset > references.section(key)?.size {
            return Err(LinkError::InvalidReference);
        }
        Ok(IMAGE_BASE + (bases[group] + position) as u64 + offset)
    };
    let recorded_address = |target: &interface_records::Target| {
        let (key, offset) = references.recorded(target)?;
        section_address(key, offset)
            .map_err(|error| ProgramLinkError::Unsupported(error.to_string()))
    };
    let interface_code_address = IMAGE_BASE + (TEXT_OFFSET + interface_code) as u64;
    let interface_symbols: BTreeMap<_, _> = interface_stubs
        .decide(interface_code_address, recorded_address)
        .map_err(LinkError::Interface)?
        .into_iter()
        .collect();
    interface_stubs
        .write(
            &mut contents[TEXT],
            interface_code as u64,
            interface_code_address,
            NativeTarget::new(Arch::Aarch64, Os::MacOs),
        )
        .map_err(LinkError::Interface)?;

    let mut rebases = Vec::new();
    let mut binds = Vec::new();
    for (&target, &offset) in &slots {
        match target {
            Target::Section(key, value) => {
                let address = section_address(key, value)?;
                contents[DATA][offset..offset + 8].copy_from_slice(&address.to_le_bytes());
                rebases.push((DATA_SEGMENT, offset as u64));
            }
            Target::Import(name) => binds.push((DATA_SEGMENT, offset as u64, name)),
            Target::Interface(name) => {
                let address = interface_symbols
                    .get(name)
                    .ok_or(LinkError::UndefinedSymbol(name))?;
                contents[DATA][offset..offset + 8].copy_from_slice(&address.to_le_bytes());
                rebases.push((DATA_SEGMENT, offset as u64));
            }
        }
    }
    for (target, offset) in &stubs {
        let address = IMAGE_BASE + (layout.data_offset + slots[target]) as u64;
        for (index, kind) in [
            macho::ARM64_RELOC_GOT_LOAD_PAGE21,
            macho::ARM64_RELOC_GOT_LOAD_PAGEOFF12,
        ]
        .into_iter()
        .enumerate()
        {
            let offset = offset + index * 4;
            macho_relocation::apply(
                &mut contents[TEXT][offset..offset + 4],
                kind,
                IMAGE_BASE + (TEXT_OFFSET + offset) as u64,
                address,
                0,
            )
            .map_err(LinkError::InvalidRelocation)?;
        }
    }

    for (key, targets) in retained {
        let section = references.section(key)?;
        let (group, base) = positions[&key];
        for (relocation, target) in section.relocations.iter().zip(targets) {
            let offset = base + relocation.offset as usize;
            let field = &mut contents[group][offset..offset + usize::from(relocation.width)];
            let place = section_address(key, u64::from(relocation.offset))?;
            let mut addend = i64::from(relocation.addend);
            if relocation.kind == macho::ARM64_RELOC_UNSIGNED {
                if group != DATA
                    || offset & 7 != 0
                    || u64::from(relocation.offset) + 8 > section.data.len() as u64
                {
                    return Err(LinkError::InvalidReference);
                }
                let original =
                    u64::from_le_bytes(field.try_into().map_err(|_| LinkError::InvalidReference)?);
                if let RelocationTarget::Section(owner) = relocation.target {
                    let owner = references.section((key.0, owner.0))?;
                    let offset = original
                        .checked_sub(owner.original_address)
                        .filter(|offset| *offset <= owner.size)
                        .ok_or(LinkError::InvalidReference)?;
                    addend = i64::try_from(offset).map_err(|_| LinkError::InvalidReference)?;
                } else {
                    addend = original as i64;
                }
                if let Target::Import(name) = target {
                    if addend != 0 {
                        return Err(LinkError::InvalidReference);
                    }
                    binds.push((DATA_SEGMENT, offset as u64, name));
                    continue;
                }
                rebases.push((DATA_SEGMENT, offset as u64));
            }
            let address = if got(relocation.kind) {
                IMAGE_BASE + (layout.data_offset + slots[&target]) as u64
            } else {
                match target {
                    Target::Section(owner, value) => section_address(owner, value)?,
                    Target::Import(name) if relocation.kind == macho::ARM64_RELOC_BRANCH26 => {
                        if addend != 0 {
                            return Err(LinkError::InvalidReference);
                        }
                        let stub = stubs
                            .get(&Target::Import(name))
                            .ok_or(LinkError::InvalidReference)?;
                        IMAGE_BASE + (TEXT_OFFSET + stub) as u64
                    }
                    Target::Import(_) => return Err(LinkError::InvalidReference),
                    Target::Interface(name) => *interface_symbols
                        .get(name)
                        .ok_or(LinkError::UndefinedSymbol(name))?,
                }
            };
            macho_relocation::apply(field, relocation.kind, place, address, addend)
                .map_err(LinkError::InvalidRelocation)?;
        }
    }
    let data_address = IMAGE_BASE + layout.data_offset as u64;
    interface_stubs
        .tables()
        .write_pointers(
            data_address + tables as u64,
            recorded_address,
            |address, value, descriptor| {
                let invalid = || {
                    ProgramLinkError::Unsupported("interface pointer outside Mach-O data".into())
                };
                let offset = address
                    .checked_sub(data_address)
                    .filter(|offset| offset & 7 == 0)
                    .ok_or_else(invalid)?;
                let field = contents[DATA]
                    .get_mut(offset as usize..)
                    .and_then(|bytes| bytes.first_chunk_mut::<8>())
                    .ok_or_else(invalid)?;
                if descriptor && *field != [0; 8] {
                    return Err(ProgramLinkError::Unsupported(
                        "a type's interface table field is already filled".into(),
                    ));
                }
                *field = value.to_le_bytes();
                if value != 0 {
                    rebases.push((DATA_SEGMENT, offset));
                }
                Ok(())
            },
        )
        .map_err(LinkError::Interface)?;
    let fixups = build_fixups(rebases, binds).map_err(LinkError::InvalidFixup)?;
    let sections = Sections {
        text: &contents[TEXT],
        read_only: &contents[READ_ONLY],
        data: &contents[DATA],
    };
    let entry_in_text = positions[&entry_key].1 + entry_offset as usize;
    macho_image::write_image(sections, &fixups, entry_in_text, "krusty-native")
        .ok_or(LinkError::ImageOverflow)
}

#[cfg(test)]
mod tests {
    use object::write;
    use object::{
        Architecture, BinaryFormat, Endianness, SectionKind, SymbolFlags, SymbolKind, SymbolScope,
    };

    use super::*;

    #[test]
    fn rejects_an_object_that_defines_a_reserved_interface_stub() {
        let mut object = write::Object::new(
            BinaryFormat::MachO,
            Architecture::Aarch64,
            Endianness::Little,
        );
        let text = object.add_section(b"__TEXT".to_vec(), b"__text".to_vec(), SectionKind::Text);
        object.append_section_data(text, &[0xc0, 0x03, 0x5f, 0xd6], 4);
        object.add_symbol(write::Symbol {
            name: b"kt_itf_probe_0".to_vec(),
            value: 0,
            size: 4,
            kind: SymbolKind::Text,
            scope: SymbolScope::Dynamic,
            weak: false,
            section: write::SymbolSection::Section(text),
            flags: SymbolFlags::None,
        });
        let input = object.write().unwrap();
        let error = link(&[&input]).unwrap_err();
        let LinkError::Interface(ProgramLinkError::DuplicateSymbol(name)) = error else {
            panic!("expected duplicate interface stub, got {error:?}");
        };
        assert_eq!(
            name,
            "kt_itf_probe_0 (an interface stub, which only the link defines)"
        );
    }
}

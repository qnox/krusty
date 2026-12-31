//! The static libraries an interop library carries (`included/*.a`), linked as a linker links an
//! archive: a member is taken only when it defines a symbol the program still needs.
//!
//! Taking every member would pull in ones the program never uses, and their own missing or
//! duplicate symbols would then fail a link they have no part in.

use crate::linker::{symbol_names, ProgramLinkError};
use crate::NativeTarget;
use krusty::fx_hash::HashSet;

/// One relocatable object of an archive and the global symbols it defines and references.
#[derive(Clone, Debug)]
struct Member {
    object: Vec<u8>,
    defined: HashSet<String>,
    referenced: HashSet<String>,
}

/// The members of the static libraries of one program's interop libraries.
#[derive(Clone, Debug)]
pub struct IncludedArchives {
    target: NativeTarget,
    members: Vec<Member>,
}

impl IncludedArchives {
    pub(crate) fn new(target: NativeTarget) -> Self {
        Self {
            target,
            members: Vec::new(),
        }
    }

    /// Add the relocatable members of the GNU `ar` archive `bytes`.
    pub(crate) fn add(&mut self, bytes: &[u8]) -> Result<(), String> {
        for object in archive_objects(bytes)? {
            let (defined, referenced) = symbol_names(&[&object], self.target.arch)
                .map_err(|error| format!("has a member that is not a usable object: {error}"))?;
            self.members.push(Member {
                object,
                defined,
                referenced,
            });
        }
        Ok(())
    }

    /// The members to link with `program_objects`: each that defines a symbol still undefined,
    /// repeated for the symbols the members taken reference. A member nothing needs is left out.
    pub fn objects_for(&self, program_objects: &[&[u8]]) -> Result<Vec<Vec<u8>>, ProgramLinkError> {
        if self.members.is_empty() {
            return Ok(Vec::new());
        }
        let (mut defined, mut needed) = symbol_names(program_objects, self.target.arch)?;
        needed.retain(|name| !defined.contains(name));
        let mut taken = vec![false; self.members.len()];
        let mut objects = Vec::new();
        loop {
            let Some(index) = (0..self.members.len()).find(|&index| {
                !taken[index]
                    && self.members[index]
                        .defined
                        .iter()
                        .any(|name| needed.contains(name))
            }) else {
                return Ok(objects);
            };
            taken[index] = true;
            let member = &self.members[index];
            defined.extend(member.defined.iter().cloned());
            needed.extend(member.referenced.iter().cloned());
            needed.retain(|name| !defined.contains(name));
            objects.push(member.object.clone());
        }
    }
}

/// The members of a GNU `ar` archive that are relocatable objects, in order. The symbol table and
/// the long-name table are skipped.
fn archive_objects(bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let body = bytes
        .strip_prefix(b"!<arch>\n")
        .ok_or("is not an ar archive")?;
    let mut objects = Vec::new();
    let mut at = 0;
    while at + 60 <= body.len() {
        let header = &body[at..at + 60];
        let name = String::from_utf8_lossy(&header[..16]).trim().to_string();
        let size: usize = String::from_utf8_lossy(&header[48..58])
            .trim()
            .parse()
            .map_err(|_| "has a member with an unreadable size".to_string())?;
        let start = at + 60;
        let data = body
            .get(start..start + size)
            .ok_or("has a member that ends past the archive")?;
        if name != "/" && name != "//" && data.starts_with(b"\x7fELF") {
            objects.push(data.to_vec());
        }
        at = start + size + size % 2;
    }
    Ok(objects)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Arch, Os};
    use object::write::{Object, Symbol, SymbolSection};
    use object::{Architecture, BinaryFormat, Endianness, SymbolFlags, SymbolKind, SymbolScope};

    /// An x86-64 object defining `defines` (in `.text`) and referencing `references`.
    fn object(defines: &[&str], references: &[&str]) -> Vec<u8> {
        let mut file = Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
        let text = file.add_section(Vec::new(), b".text".to_vec(), object::SectionKind::Text);
        file.append_section_data(text, &[0xc3], 1);
        for name in defines {
            file.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value: 0,
                size: 1,
                kind: SymbolKind::Text,
                scope: SymbolScope::Dynamic,
                weak: false,
                section: SymbolSection::Section(text),
                flags: SymbolFlags::None,
            });
        }
        for name in references {
            file.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value: 0,
                size: 0,
                kind: SymbolKind::Text,
                scope: SymbolScope::Unknown,
                weak: false,
                section: SymbolSection::Undefined,
                flags: SymbolFlags::None,
            });
        }
        file.write().expect("writes the object")
    }

    fn archives(members: &[(&[&str], &[&str])]) -> IncludedArchives {
        let target = NativeTarget::new(Arch::X86_64, Os::Linux);
        let mut archives = IncludedArchives::new(target);
        for (defines, references) in members {
            let object = object(defines, references);
            let (defined, referenced) =
                symbol_names(&[&object], Arch::X86_64).expect("reads the object");
            archives.members.push(Member {
                object,
                defined,
                referenced,
            });
        }
        archives
    }

    fn defined_by(objects: &[Vec<u8>]) -> Vec<Vec<String>> {
        objects
            .iter()
            .map(|bytes| {
                let (defined, _) = symbol_names(&[bytes], Arch::X86_64).expect("reads the object");
                let mut names: Vec<_> = defined.into_iter().collect();
                names.sort();
                names
            })
            .collect()
    }

    #[test]
    fn a_member_is_taken_only_for_a_symbol_the_program_still_needs() {
        let program = object(&["program_entry", "shared"], &["needed"]);
        let archives = archives(&[
            // Needed, and it needs `dependency` in turn.
            (&["needed"], &["dependency"]),
            (&["dependency"], &[]),
            // Nothing needs these: one references a symbol nothing defines, one defines a symbol
            // the program already has.
            (&["unused"], &["nothing_defines_this"]),
            (&["shared"], &[]),
        ]);
        let taken = archives.objects_for(&[&program]).expect("selects members");
        assert_eq!(
            defined_by(&taken),
            vec![vec!["needed".to_owned()], vec!["dependency".to_owned()]]
        );
    }

    #[test]
    fn no_member_is_taken_when_the_program_needs_nothing_from_the_archives() {
        let program = object(&["program_entry"], &[]);
        let archives = archives(&[(&["unused"], &["nothing_defines_this"])]);
        assert_eq!(
            archives.objects_for(&[&program]).expect("selects members"),
            Vec::<Vec<u8>>::new()
        );
    }
}

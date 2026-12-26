//! Loader bytecode for rebasing image-relative pointers and binding libSystem imports.

use object::macho;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum FixupError {
    OverlappingSlots,
    InvalidSlot,
    InvalidSymbol,
}

#[derive(Debug)]
pub(super) struct Fixups {
    pub(super) rebase: Vec<u8>,
    pub(super) bind: Vec<u8>,
}

pub(super) fn build_fixups<'a>(
    rebases: impl IntoIterator<Item = (u8, u64)>,
    binds: impl IntoIterator<Item = (u8, u64, &'a str)>,
) -> Result<Fixups, FixupError> {
    let mut pointers: Vec<_> = rebases
        .into_iter()
        .map(|(segment, offset)| (segment, offset, None))
        .chain(
            binds
                .into_iter()
                .map(|(segment, offset, name)| (segment, offset, Some(name))),
        )
        .collect();
    pointers.sort_unstable_by_key(|&(segment, offset, _)| (segment, offset));
    if pointers
        .iter()
        .any(|&(segment, offset, _)| segment > 15 || offset.checked_add(8).is_none())
    {
        return Err(FixupError::InvalidSlot);
    }
    if pointers
        .windows(2)
        .any(|pair| pair[0].0 == pair[1].0 && pair[0].1 + 8 > pair[1].1)
    {
        return Err(FixupError::OverlappingSlots);
    }

    let mut bind = Vec::new();
    let mut rebases = Vec::new();
    for (segment, offset, name) in pointers {
        let Some(name) = name else {
            rebases.push((segment, offset));
            continue;
        };
        if name.is_empty() || name.as_bytes().contains(&0) {
            return Err(FixupError::InvalidSymbol);
        }
        if bind.is_empty() {
            bind.push(macho::BIND_OPCODE_SET_DYLIB_ORDINAL_IMM.0 | 1);
            bind.push(macho::BIND_OPCODE_SET_TYPE_IMM.0 | macho::BIND_TYPE_POINTER.0);
        }
        bind.push(macho::BIND_OPCODE_SET_SYMBOL_TRAILING_FLAGS_IMM.0);
        bind.extend_from_slice(name.as_bytes());
        bind.push(0);
        bind.push(macho::BIND_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB.0 | segment);
        uleb(&mut bind, offset);
        bind.push(macho::BIND_OPCODE_DO_BIND.0);
    }
    if !bind.is_empty() {
        bind.push(macho::BIND_OPCODE_DONE.0);
    }

    let mut rebase = Vec::new();
    if !rebases.is_empty() {
        rebase.push(macho::REBASE_OPCODE_SET_TYPE_IMM.0 | macho::REBASE_TYPE_POINTER.0);
        for run in rebases.chunk_by(|left, right| left.0 == right.0 && left.1 + 8 == right.1) {
            let (segment, offset) = run[0];
            rebase.push(macho::REBASE_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB.0 | segment);
            uleb(&mut rebase, offset);
            if run.len() <= 15 {
                rebase.push(macho::REBASE_OPCODE_DO_REBASE_IMM_TIMES.0 | run.len() as u8);
            } else {
                rebase.push(macho::REBASE_OPCODE_DO_REBASE_ULEB_TIMES.0);
                uleb(&mut rebase, run.len() as u64);
            }
        }
        rebase.push(macho::REBASE_OPCODE_DONE.0);
    }
    Ok(Fixups { rebase, bind })
}

fn uleb(output: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        output.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_rebase_runs_and_symbol_bindings() {
        let fixups = build_fixups(
            [(2, 0x80), (2, 0x88), (3, 0)],
            [(2, 0, "_write"), (2, 0x90, "_read")],
        )
        .unwrap();
        assert_eq!(fixups.rebase, [0x11, 0x22, 0x80, 1, 0x52, 0x23, 0, 0x51, 0]);
        assert_eq!(
            fixups.bind,
            b"\x11\x51\x40_write\0\x72\x00\x90\x40_read\0\x72\x90\x01\x90\0"
        );
    }

    #[test]
    fn rejects_conflicting_and_unencodable_slots() {
        assert_eq!(
            build_fixups([(2, 0)], [(2, 4, "_write")]).unwrap_err(),
            FixupError::OverlappingSlots
        );
        assert_eq!(
            build_fixups([(16, 0)], []).unwrap_err(),
            FixupError::InvalidSlot
        );
        assert_eq!(
            build_fixups([], [(2, 0, "_write\0")]).unwrap_err(),
            FixupError::InvalidSymbol
        );
        let empty = build_fixups([], []).unwrap();
        assert!(empty.rebase.is_empty() && empty.bind.is_empty());
    }
}

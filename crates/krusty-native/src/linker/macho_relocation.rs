//! Applies AArch64 Mach-O relocations after the linker resolves symbols and GOT slots.

use object::macho::{self, RelocationType};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum PatchError {
    Unsupported(RelocationType),
    Truncated,
    InvalidInstruction,
    OutOfRange,
}

/// Returns whether the image needs a pointer rebase at this location.
pub(super) fn apply(
    field: &mut [u8],
    kind: RelocationType,
    place: u64,
    target: u64,
    addend: i64,
) -> Result<bool, PatchError> {
    let target = i128::from(target) + i128::from(addend);
    let target = u64::try_from(target).map_err(|_| PatchError::OutOfRange)?;
    if kind == macho::ARM64_RELOC_UNSIGNED {
        let field = field.first_chunk_mut::<8>().ok_or(PatchError::Truncated)?;
        *field = target.to_le_bytes();
        return Ok(true);
    }

    let field = field.first_chunk_mut::<4>().ok_or(PatchError::Truncated)?;
    let opcode = u32::from_le_bytes(*field);
    let patched = match kind {
        macho::ARM64_RELOC_BRANCH26 => {
            if opcode & 0x7c00_0000 != 0x1400_0000 {
                return Err(PatchError::InvalidInstruction);
            }
            let displacement = i128::from(target) - i128::from(place);
            if displacement & 3 != 0 || !(-(1 << 27)..(1 << 27)).contains(&displacement) {
                return Err(PatchError::OutOfRange);
            }
            (opcode & !0x03ff_ffff) | ((displacement >> 2) as u32 & 0x03ff_ffff)
        }
        macho::ARM64_RELOC_PAGE21 | macho::ARM64_RELOC_GOT_LOAD_PAGE21 => {
            if opcode & 0x9f00_0000 != 0x9000_0000 {
                return Err(PatchError::InvalidInstruction);
            }
            let pages = i128::from(target >> 12) - i128::from(place >> 12);
            if !(-(1 << 20)..(1 << 20)).contains(&pages) {
                return Err(PatchError::OutOfRange);
            }
            let pages = pages as u32;
            (opcode & !((3 << 29) | (0x7ffff << 5)))
                | ((pages & 3) << 29)
                | (((pages >> 2) & 0x7ffff) << 5)
        }
        macho::ARM64_RELOC_PAGEOFF12 | macho::ARM64_RELOC_GOT_LOAD_PAGEOFF12 => {
            if kind == macho::ARM64_RELOC_GOT_LOAD_PAGEOFF12 && opcode & 0xffc0_0000 != 0xf940_0000
            {
                return Err(PatchError::InvalidInstruction);
            }
            let shift = if opcode & 0x3b00_0000 == 0x3900_0000 {
                // Vector Q load/store has its size in the opc field instead of size[31:30].
                if opcode & 0x0480_0000 == 0x0480_0000 {
                    4
                } else {
                    opcode >> 30
                }
            } else if opcode & 0x7fc0_0000 == 0x1100_0000 {
                0
            } else {
                return Err(PatchError::InvalidInstruction);
            };
            let offset = target as u32 & 0xfff;
            if offset & ((1 << shift) - 1) != 0 {
                return Err(PatchError::OutOfRange);
            }
            (opcode & !(0xfff << 10)) | ((offset >> shift) << 10)
        }
        other => return Err(PatchError::Unsupported(other)),
    };
    *field = patched.to_le_bytes();
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(
        kind: RelocationType,
        opcode: u32,
        place: u64,
        target: u64,
    ) -> Result<u32, PatchError> {
        let mut bytes = opcode.to_le_bytes();
        apply(&mut bytes, kind, place, target, 0)?;
        Ok(u32::from_le_bytes(bytes))
    }

    #[test]
    fn patches_branches_and_page_deltas() {
        assert_eq!(
            patch(macho::ARM64_RELOC_BRANCH26, 0x9400_0000, 0x1000, 0xffc),
            Ok(0x97ff_ffff)
        );
        assert_eq!(
            patch(macho::ARM64_RELOC_PAGE21, 0x9000_0004, 0x1ffc, 0x4000),
            Ok(0xf000_0004)
        );
        assert_eq!(
            patch(macho::ARM64_RELOC_BRANCH26, 0x9400_0000, 0x1000, 0x1001),
            Err(PatchError::OutOfRange)
        );
    }

    #[test]
    fn page_offset_uses_the_instruction_access_size() {
        let kind = macho::ARM64_RELOC_PAGEOFF12;
        assert_eq!(patch(kind, 0x9100_0000, 0x1000, 0x2150), Ok(0x9105_4000));
        assert_eq!(patch(kind, 0xf940_0000, 0x1000, 0x2150), Ok(0xf940_a800));
        assert_eq!(patch(kind, 0x3dc0_0000, 0x1000, 0x2150), Ok(0x3dc0_5400));
        assert_eq!(
            patch(kind, 0xf940_0000, 0x1000, 0x2151),
            Err(PatchError::OutOfRange)
        );
        assert_eq!(
            patch(kind, 0xd65f_03c0, 0x1000, 0x2150),
            Err(PatchError::InvalidInstruction)
        );
    }

    #[test]
    fn absolute_pointer_records_a_rebase() {
        let mut bytes = 0_u64.to_le_bytes();
        assert_eq!(
            apply(&mut bytes, macho::ARM64_RELOC_UNSIGNED, 0, 0x1400, -16),
            Ok(true)
        );
        assert_eq!(u64::from_le_bytes(bytes), 0x13f0);
    }
}

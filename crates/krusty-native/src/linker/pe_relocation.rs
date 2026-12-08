//! Applies implicit AMD64 COFF addends to locations in a PE32+ image.

const AMD64_ADDR64: u16 = 0x0001;
const AMD64_REL32: u16 = 0x0004;
const AMD64_REL32_5: u16 = 0x0009;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum RelocationError {
    Unsupported(u16),
    Truncated,
    OutOfRange,
}

pub(super) fn field_size(kind: u16) -> Result<u32, RelocationError> {
    match kind {
        AMD64_ADDR64 => Ok(8),
        AMD64_REL32..=AMD64_REL32_5 => Ok(4),
        _ => Err(RelocationError::Unsupported(kind)),
    }
}

/// Returns whether the loader needs a DIR64 base relocation for this location.
pub(super) fn apply(
    field: &mut [u8],
    kind: u16,
    target_rva: u32,
    field_rva: u32,
    image_base: u64,
) -> Result<bool, RelocationError> {
    match kind {
        AMD64_ADDR64 => {
            let field = field
                .first_chunk_mut::<8>()
                .ok_or(RelocationError::Truncated)?;
            let addend = i64::from_le_bytes(*field);
            let address = i128::from(image_base) + i128::from(target_rva) + i128::from(addend);
            *field = u64::try_from(address)
                .map_err(|_| RelocationError::OutOfRange)?
                .to_le_bytes();
            Ok(true)
        }
        AMD64_REL32..=AMD64_REL32_5 => {
            let field = field
                .first_chunk_mut::<4>()
                .ok_or(RelocationError::Truncated)?;
            let addend = i32::from_le_bytes(*field);
            let next_instruction = i64::from(field_rva) + 4 + i64::from(kind - AMD64_REL32);
            let displacement = i64::from(target_rva) + i64::from(addend) - next_instruction;
            *field = i32::try_from(displacement)
                .map_err(|_| RelocationError::OutOfRange)?
                .to_le_bytes();
            Ok(false)
        }
        _ => Err(RelocationError::Unsupported(kind)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_implicit_addends() {
        let mut relative = (-3_i32).to_le_bytes();
        assert_eq!(
            apply(&mut relative, 6, 0x1120, 0x1000, 0x140000000),
            Ok(false)
        );
        assert_eq!(i32::from_le_bytes(relative), 0x117);
        let mut absolute = 5_i64.to_le_bytes();
        assert_eq!(
            apply(&mut absolute, 1, 0x1120, 0x1000, 0x140000000),
            Ok(true)
        );
        assert_eq!(u64::from_le_bytes(absolute), 0x140001125);
    }

    #[test]
    fn rejects_invalid_relocations_without_writing() {
        let mut bytes = [0; 4];
        assert_eq!(
            apply(&mut bytes[..3], 4, 0, 0, 0),
            Err(RelocationError::Truncated)
        );
        assert_eq!(
            apply(&mut bytes, 4, u32::MAX, 0, 0),
            Err(RelocationError::OutOfRange)
        );
        assert_eq!(
            apply(&mut bytes, 0xff, 0, 0, 0),
            Err(RelocationError::Unsupported(0xff))
        );
        assert_eq!(bytes, [0; 4]);
    }
}

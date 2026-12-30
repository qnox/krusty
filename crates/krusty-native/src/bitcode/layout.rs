//! Sizes, alignments and field offsets of the types of a module, as the LP64 targets krusty
//! generates code for lay them out: every scalar is aligned to its size, a struct pads each field
//! to its alignment and its size to its largest one, and an array is its element repeated.

use super::module::{Module, Type, TypeId};

/// The size and alignment of `ty` in bytes, or `None` for a type with no layout here (void,
/// function, an integer width that is not 1, 8, 16, 32 or 64).
pub(super) fn size_align(module: &Module, ty: TypeId) -> Option<(u64, u64)> {
    Some(match module.type_of(ty) {
        Type::Integer(1 | 8) => (1, 1),
        Type::Integer(16) => (2, 2),
        Type::Integer(32) | Type::Float => (4, 4),
        Type::Integer(64) | Type::Double | Type::Pointer => (8, 8),
        Type::Array { length, element } => {
            let (size, align) = size_align(module, *element)?;
            (size.checked_mul(*length)?, align)
        }
        Type::Struct { packed, fields } => {
            let mut offset = 0u64;
            let mut largest = 1u64;
            for field in fields {
                let (size, align) = size_align(module, *field)?;
                let align = if *packed { 1 } else { align };
                offset = offset.next_multiple_of(align).checked_add(size)?;
                largest = largest.max(align);
            }
            (offset.next_multiple_of(largest), largest)
        }
        _ => return None,
    })
}

/// The byte offset of field `index` of the struct `ty`, with the field's type.
pub(super) fn field_offset(module: &Module, ty: TypeId, index: u64) -> Option<(u64, TypeId)> {
    let Type::Struct { packed, fields } = module.type_of(ty) else {
        return None;
    };
    let mut offset = 0u64;
    for (position, field) in fields.iter().enumerate() {
        let (size, align) = size_align(module, *field)?;
        let align = if *packed { 1 } else { align };
        offset = offset.next_multiple_of(align);
        if position as u64 == index {
            return Some((offset, *field));
        }
        offset = offset.checked_add(size)?;
    }
    None
}

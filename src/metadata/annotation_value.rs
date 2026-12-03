//! The typed value of a primitive annotation argument read from Kotlin metadata.

/// The value of a primitive kind (`BYTE 0` through `BOOLEAN 7`), unsigned when `flags` says so.
/// `None` for any other kind, or a flag or payload the common contract cannot carry.
pub(crate) fn primitive_annotation_value(
    value: &crate::metadata::decode::AnnotationArgumentValue,
) -> Option<crate::types::AnnotationValue> {
    use crate::types::AnnotationValue;
    // `Value.flags` bit 0 is IS_UNSIGNED; every other flag is unmodelled.
    if value.flags & !1 != 0 {
        return None;
    }
    let integer = || value.integer;
    if value.flags == 1 {
        return Some(match value.kind {
            0 => AnnotationValue::UByte(i8::try_from(integer()?).ok()? as u8),
            2 => AnnotationValue::UShort(i16::try_from(integer()?).ok()? as u16),
            3 => AnnotationValue::UInt(i32::try_from(integer()?).ok()? as u32),
            4 => AnnotationValue::ULong(integer()? as u64),
            _ => return None,
        });
    }
    Some(match value.kind {
        0 => AnnotationValue::Byte(i8::try_from(integer()?).ok()?),
        1 => AnnotationValue::Char(u16::try_from(integer()?).ok()?),
        2 => AnnotationValue::Short(i16::try_from(integer()?).ok()?),
        3 => AnnotationValue::Int(i32::try_from(integer()?).ok()?),
        4 => AnnotationValue::Long(integer()?),
        5 => AnnotationValue::Float(value.float?),
        6 => AnnotationValue::Double(value.double?),
        7 => AnnotationValue::Boolean(integer()? != 0),
        _ => return None,
    })
}

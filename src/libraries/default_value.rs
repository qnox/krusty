//! File-independent closed default values attached to callable metadata.

use crate::types::{AnnotationValue, Ty, TypeName};

/// A source default value captured without an AST/file identity. Providers attach these directly to
/// callable metadata so any selected source callable can be lowered without looking its declaration
/// up again. Unrepresentable defaults remain `None` and therefore cannot be silently miscompiled.
#[derive(Clone, Debug, PartialEq)]
pub enum DefaultValue {
    Int(i64),
    Long(i64),
    Double(f64),
    Float(f32),
    Bool(bool),
    Char(u16),
    Str(crate::kt_string::KtString),
    Null,
    Object(TypeName),
    /// An enum entry (`E.B`).
    EnumEntry {
        classifier: TypeName,
        name: String,
    },
    /// An unbound class literal (`B::class`, `Int::class`, or `Array<String>::class`).
    ///
    /// The full semantic type is the literal's identity. Restricting this to an object classifier
    /// loses primitive and array literals before a backend can choose their representation.
    KClass(Ty),
    /// A closed array: `arrayOf`, a primitive array factory, or a collection literal.
    Array {
        array_type: Ty,
        elements: Vec<DefaultValue>,
    },
    /// A nested annotation instance whose every member value is present.
    Annotation {
        constructor: Option<crate::fir::DeclarationId>,
        classifier: TypeName,
        members: Vec<(String, Ty)>,
        values: Vec<DefaultValue>,
        defaults: Vec<Option<DefaultValue>>,
        arguments: super::AnnotationArgumentProvenance,
    },
}

impl DefaultValue {
    /// This value as the annotation element value of an element declared `ty`. A singleton object
    /// or `null` is no element value.
    pub(crate) fn annotation_value(&self, ty: Ty) -> Option<AnnotationValue> {
        let ty = ty.non_null();
        Some(match self {
            Self::Int(value) if ty == Ty::Byte => AnnotationValue::Byte(*value as i8),
            Self::Int(value) if ty == Ty::Short => AnnotationValue::Short(*value as i16),
            Self::Int(value) if ty == Ty::UByte => AnnotationValue::UByte(*value as u8),
            Self::Int(value) if ty == Ty::UShort => AnnotationValue::UShort(*value as u16),
            Self::Int(value) if ty == Ty::UInt => AnnotationValue::UInt(*value as u32),
            Self::Int(value) => AnnotationValue::Int(*value as i32),
            Self::Long(value) if ty == Ty::ULong => AnnotationValue::ULong(*value as u64),
            Self::Long(value) => AnnotationValue::Long(*value),
            Self::Double(value) => AnnotationValue::Double(*value),
            Self::Float(value) => AnnotationValue::Float(*value),
            Self::Bool(value) => AnnotationValue::Boolean(*value),
            Self::Char(value) => AnnotationValue::Char(*value),
            Self::Str(value) => AnnotationValue::String(value.clone()),
            Self::EnumEntry { classifier, name } => {
                AnnotationValue::Enum(*classifier, name.clone())
            }
            Self::KClass(literal) => AnnotationValue::Class(*literal),
            Self::Array {
                array_type,
                elements,
            } => {
                let element = array_type.array_read_elem()?;
                AnnotationValue::Array(
                    elements
                        .iter()
                        .map(|value| value.annotation_value(element))
                        .collect::<Option<_>>()?,
                )
            }
            Self::Annotation {
                classifier,
                members,
                values,
                arguments,
                ..
            } => AnnotationValue::Annotation {
                internal: *classifier,
                // What the nested construction left to its own declaration stays left to it.
                values: members
                    .iter()
                    .zip(values)
                    .enumerate()
                    .filter(|&(ordinal, _)| !arguments.omits(ordinal as u32))
                    .map(|(_, ((name, ty), value))| {
                        Some((name.clone(), value.annotation_value(*ty)?))
                    })
                    .collect::<Option<_>>()?,
                written: None,
            },
            Self::Null | Self::Object(_) => return None,
        })
    }

    pub fn fills_param_ty(&self, ty: Ty) -> bool {
        match self {
            Self::Int(_) => ty.int_arithmetic_repr() == Ty::Int,
            Self::Long(_) => ty == Ty::Long,
            Self::Double(_) => ty == Ty::Double,
            Self::Float(_) => ty == Ty::Float,
            Self::Bool(_) => ty == Ty::Boolean,
            Self::Char(_) => ty == Ty::Char,
            Self::Str(_) => ty == Ty::String,
            Self::Null => ty.is_reference(),
            Self::Object(_)
            | Self::EnumEntry { .. }
            | Self::KClass(_)
            | Self::Array { .. }
            | Self::Annotation { .. } => false,
        }
    }
}

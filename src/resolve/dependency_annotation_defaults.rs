//! Declaration defaults of a dependency annotation constructed as a value (`Ann()`).
//!
//! The provider records the default each element declares (a JVM `AnnotationDefault`, for
//! example). Each value is checked against the element's declared type and closed into the same
//! file-independent [`DefaultValue`] a module annotation's defaults use, so checked FIR carries one
//! shape whatever declared the annotation.

use super::ResolvedAnnotationConstruction;
use crate::libraries::{AnnotationArgumentProvenance, DefaultValue, LibraryMember, LibraryType};
use crate::symbol_source::SymbolSource;
use crate::types::{AnnotationValue, Ty};

/// The construction shape of the dependency annotation `classifier` through its selected
/// constructor `member`. A default the constructor itself publishes wins; every other element takes
/// the default its declaration records. `None` when the provider publishes no complete shape.
pub(super) fn dependency_construction(
    libraries: &dyn SymbolSource,
    classifier: &LibraryType,
    member: &LibraryMember,
) -> Option<ResolvedAnnotationConstruction> {
    let parameters = classifier.annotation_application()?.parameters;
    if parameters.names.len() != parameters.types.len()
        || parameters.names.len() != member.params.len()
    {
        return None;
    }
    let members = parameters
        .names
        .into_iter()
        .zip(parameters.types)
        .collect::<Vec<_>>();
    let mut defaults = member.default_values.clone();
    defaults.resize(members.len(), None);
    for (default, declared) in defaults.iter_mut().zip(dependency_annotation_defaults(
        libraries, classifier, &members,
    )) {
        if default.is_none() {
            *default = declared;
        }
    }
    Some(ResolvedAnnotationConstruction { members, defaults })
}

#[cfg(test)]
mod tests;

/// The default of each of `members`, parallel to it. An element without an evaluated default of
/// its declared type has none.
pub(crate) fn dependency_annotation_defaults(
    libraries: &dyn SymbolSource,
    classifier: &LibraryType,
    members: &[(String, Ty)],
) -> Vec<Option<DefaultValue>> {
    members
        .iter()
        .map(|(name, ty)| {
            classifier
                .annotation_element_default(name)
                .and_then(|default| default.value())
                .and_then(|value| element_default(libraries, value, *ty))
        })
        .collect()
}

/// Check a provider's element value against the element's declared type. A value of another
/// shape is no default this element can take.
fn element_default(
    libraries: &dyn SymbolSource,
    value: &AnnotationValue,
    declared: Ty,
) -> Option<DefaultValue> {
    let declared = declared.non_null();
    if let Some(element) = declared.array_read_elem() {
        let AnnotationValue::Array(values) = value else {
            return None;
        };
        return Some(DefaultValue::Array {
            array_type: declared,
            elements: values
                .iter()
                .map(|value| element_default(libraries, value, element))
                .collect::<Option<_>>()?,
        });
    }
    let classifier = declared.kotlin_class_internal();
    match value {
        AnnotationValue::Int(value) => {
            matches!(declared, Ty::Int | Ty::UInt).then_some(DefaultValue::Int(i64::from(*value)))
        }
        AnnotationValue::Byte(value) => {
            matches!(declared, Ty::Byte | Ty::UByte).then_some(DefaultValue::Int(i64::from(*value)))
        }
        AnnotationValue::Short(value) => matches!(declared, Ty::Short | Ty::UShort)
            .then_some(DefaultValue::Int(i64::from(*value))),
        AnnotationValue::Long(value) => {
            matches!(declared, Ty::Long | Ty::ULong).then_some(DefaultValue::Long(*value))
        }
        AnnotationValue::UByte(value) => {
            (declared == Ty::UByte).then_some(DefaultValue::Int(i64::from(*value)))
        }
        AnnotationValue::UShort(value) => {
            (declared == Ty::UShort).then_some(DefaultValue::Int(i64::from(*value)))
        }
        AnnotationValue::UInt(value) => {
            (declared == Ty::UInt).then_some(DefaultValue::Int(i64::from(*value)))
        }
        AnnotationValue::ULong(value) => {
            (declared == Ty::ULong).then_some(DefaultValue::Long(*value as i64))
        }
        AnnotationValue::Float(value) => {
            (declared == Ty::Float).then_some(DefaultValue::Float(*value))
        }
        AnnotationValue::Double(value) => {
            (declared == Ty::Double).then_some(DefaultValue::Double(*value))
        }
        AnnotationValue::Boolean(value) => {
            (declared == Ty::Boolean).then_some(DefaultValue::Bool(*value))
        }
        AnnotationValue::Char(value) => {
            (declared == Ty::Char).then_some(DefaultValue::Char(*value))
        }
        AnnotationValue::String(value) => {
            (declared == Ty::String).then(|| DefaultValue::Str(value.clone()))
        }
        AnnotationValue::Enum(enum_classifier, entry) => (classifier == Some(*enum_classifier))
            .then(|| DefaultValue::EnumEntry {
                classifier: *enum_classifier,
                name: entry.clone(),
            }),
        AnnotationValue::Class(target) => (classifier == Some(crate::types::wk::kclass()))
            .then_some(DefaultValue::KClass(*target)),
        AnnotationValue::Annotation {
            internal,
            values,
            written,
        } => {
            if classifier != Some(*internal) {
                return None;
            }
            let nested = libraries.classifier(*internal)?;
            let parameters = nested.annotation_application()?.parameters;
            if parameters.names.len() != parameters.types.len()
                || values
                    .iter()
                    .any(|(name, _)| !parameters.names.contains(name))
            {
                return None;
            }
            let members = parameters
                .names
                .into_iter()
                .zip(parameters.types)
                .collect::<Vec<_>>();
            let supplied = values
                .iter()
                .map(|(name, _)| {
                    let ordinal = members.iter().position(|(member, _)| member == name)?;
                    u32::try_from(ordinal).ok()
                })
                .collect::<Option<Vec<_>>>()?;
            if supplied
                .iter()
                .enumerate()
                .any(|(index, ordinal)| supplied[..index].contains(ordinal))
            {
                return None;
            }
            let omitted = (0..members.len())
                .map(|ordinal| u32::try_from(ordinal).ok())
                .collect::<Option<Vec<_>>>()?
                .into_iter()
                .filter(|ordinal| !supplied.contains(ordinal))
                .collect();
            let written = match written {
                Some(written) => Some(
                    written
                        .order
                        .iter()
                        .map(|ordinal| supplied.get(usize::from(*ordinal)).copied())
                        .collect::<Option<Vec<_>>>()?,
                ),
                None => None,
            };
            let arguments = AnnotationArgumentProvenance::checked(members.len(), written, omitted)?;
            // A nested default lists only its explicit arguments; every other member takes that
            // annotation's own declaration default.
            let declared_defaults = dependency_annotation_defaults(libraries, &nested, &members);
            let values = members
                .iter()
                .zip(&declared_defaults)
                .map(|((member, ty), declared)| {
                    match values.iter().find(|(name, _)| name == member) {
                        Some((_, value)) => element_default(libraries, value, *ty).map(Some),
                        // An omitted member takes the declaration's default, if it has one.
                        None => declared.is_some().then_some(None),
                    }
                })
                .collect::<Option<Vec<_>>>()?;
            Some(DefaultValue::Annotation {
                classifier: *internal,
                // A classpath annotation has no declaration in this module.
                constructor: None,
                members,
                values,
                defaults: declared_defaults,
                arguments,
            })
        }
        AnnotationValue::Array(_) => None,
    }
}

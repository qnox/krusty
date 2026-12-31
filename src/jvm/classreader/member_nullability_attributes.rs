//! Nullability facts decoded from declaration and type-use member attributes.
//!
//! A declaration annotation on a method, parameter, or field and a `TYPE_USE` annotation on the
//! member type state the same fact. Kotlin flattens qualifiers on any nested-class segment onto the
//! member result, so a valid path may contain only `INNER_TYPE` steps. An array component, a
//! wildcard bound, and a type argument do not qualify the outer member type. A Java reference array
//! is `kotlin.Array<E>`, so an array step is that array's type argument.

use super::{read_element_value_body, ElementValueExtract, ReadError, Reader, C};
use crate::jvm::java_nullability_qualifiers::{descriptor_nullability, NullabilityQualifier};
use crate::jvm::JavaNullability;
use crate::types::TypeName;

/// `target_type` values (JVMS Table 4.7.20-A) whose annotation qualifies a member's own type.
const FIELD: u8 = 0x13;
const METHOD_RETURN: u8 = 0x14;
const METHOD_FORMAL_PARAMETER: u8 = 0x16;

/// One step of a `type_path` (JVMS 4.7.20.2) below a member type's outermost classifier. A Java
/// reference array is `kotlin.Array<E>`, so an array step is argument 0 of the array reached so
/// far. A nested-class step addresses a classifier segment, not a written type argument.
#[derive(krusty_core::canonical::Canonical, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypePathStep {
    /// The bound of a wildcard type argument (`? extends @Nullable T`).
    WildcardBound,
    /// The type argument at this index of the classifier reached so far.
    Argument(u8),
}

/// A nullability qualifier a `TYPE_USE` annotation places on a type written inside a member type:
/// `Pair<@Nullable T, @NotNull String>` qualifies arguments `[Argument(0)]` and `[Argument(1)]`.
#[derive(krusty_core::canonical::Canonical, Clone, Debug, PartialEq, Eq)]
pub struct TypeArgumentQualifier {
    pub path: Vec<TypePathStep>,
    pub nullability: JavaNullability,
}

/// A nullability qualification on one formal type parameter bound. JVMS bound index zero is
/// reserved for the class bound, including when a signature omits it.
#[derive(krusty_core::canonical::Canonical, Clone, Debug, PartialEq, Eq)]
pub struct FormalBoundQualifier {
    pub formal: u8,
    pub bound: u8,
    pub qualifier: TypeArgumentQualifier,
}

/// Qualifiers on types written in a Java class header.
#[derive(krusty_core::canonical::Canonical, Clone, Debug, Default)]
pub struct ClassTypeNullability {
    pub(super) formal_bounds: Vec<FormalBoundQualifier>,
    pub(super) supertype_arguments: Vec<(u16, TypeArgumentQualifier)>,
}

/// The qualifiers on the types written inside a method's result and parameter types, each below the
/// member type's own classifier, which `return_nullability` and `parameter_nullability` qualify.
#[derive(krusty_core::canonical::Canonical, Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeArgumentQualifiers {
    /// The method's return type, or a field's type.
    pub result: Vec<TypeArgumentQualifier>,
    /// Formal parameters by `formal_parameter_index`.
    pub parameters: Vec<Vec<TypeArgumentQualifier>>,
    pub formal_bounds: Box<[FormalBoundQualifier]>,
}

impl TypeArgumentQualifiers {
    /// The qualifiers without the first `count` parameters (a constructor's synthetic enclosing
    /// instance and captured parameters).
    pub fn skipping_parameters(&self, count: usize) -> Self {
        Self {
            result: self.result.clone(),
            parameters: self.parameters.get(count..).unwrap_or_default().to_vec(),
            formal_bounds: self.formal_bounds.clone(),
        }
    }
}

/// The member types a `Runtime*TypeAnnotations` attribute qualifies at their outermost level.
#[derive(Default)]
pub(super) struct TypeUseNullability {
    /// The field's type or the method's return type.
    pub(super) member: Option<JavaNullability>,
    /// Formal parameters by `formal_parameter_index`.
    pub(super) parameters: Vec<Option<JavaNullability>>,
    /// Qualifiers on the types written inside the member and parameter types.
    pub(super) arguments: TypeArgumentQualifiers,
    pub(super) formal_bounds: Vec<FormalBoundQualifier>,
    pub(super) supertype_arguments: Vec<(u16, TypeArgumentQualifier)>,
    /// Qualifier identities whose path addresses a type inside the return or field type. javac
    /// also writes that annotation as a declaration annotation; the path is the real position.
    pub(super) inner_member_identities: Vec<TypeName>,
    /// The same identities, one list per formal parameter.
    pub(super) inner_parameter_identities: Vec<Vec<TypeName>>,
}

/// Consume one annotation's element-value pairs and answer the nullability it states. The reader
/// stands after the annotation's type index.
pub(super) fn read_nullability_pairs(
    r: &mut Reader,
    cp: &[C],
    descriptor: &str,
) -> Result<Option<(TypeName, NullabilityQualifier)>, ReadError> {
    let utf8 = |index: u16| match cp.get(index as usize) {
        Some(C::Utf8(value)) => Some(value.as_str()),
        _ => None,
    };
    let mut when = None;
    let pair_count = r.u2()?;
    for _ in 0..pair_count {
        let name = utf8(r.u2()?);
        let tag = r.u1()? as char;
        if tag == 'e' && name == Some("when") {
            r.u2()?;
            when = utf8(r.u2()?);
        } else {
            read_element_value_body(r, cp, tag, ElementValueExtract::Skip)?;
        }
    }
    Ok(descriptor_nullability(descriptor, when))
}

pub(super) fn read_type_use_nullability(
    body: &[u8],
    cp: &[C],
    out: &mut TypeUseNullability,
) -> Result<(), ReadError> {
    let mut r = Reader { b: body, i: 0 };
    let annotation_count = r.u2()?;
    for _ in 0..annotation_count {
        let target_type = r.u1()?;
        let supertype = (target_type == 0x10).then(|| r.u2()).transpose()?;
        let (parameter, bound) = if matches!(target_type, 0x11 | 0x12) {
            (None, Some((r.u1()?, r.u1()?)))
        } else if supertype.is_some() {
            (None, None)
        } else {
            (skip_target_info(&mut r, target_type)?, None)
        };
        let path_length = r.u1()?;
        let mut is_classifier_path = true;
        // Steps into a written type. A nested-class segment is not one of those steps, so it ends
        // the argument path. An array component is argument 0 of `kotlin.Array`.
        let mut argument_path = Some(Vec::new());
        for _ in 0..path_length {
            let kind = r.u1()?;
            let argument = r.u1()?;
            if kind != 1 || argument != 0 {
                // ARRAY, WILDCARD_BOUND, and TYPE_ARGUMENT address a type below the member's
                // result classifier. Malformed INNER_TYPE entries likewise cannot establish
                // outer-member nullability.
                is_classifier_path = false;
            }
            match (kind, argument) {
                // JVMS type_path_kind 0: the component of an array type. `type_argument_index` is 0.
                (0, _) => argument_path
                    .as_mut()
                    .map(|path| path.push(TypePathStep::Argument(0))),
                (2, 0) => argument_path
                    .as_mut()
                    .map(|path| path.push(TypePathStep::WildcardBound)),
                (3, index) => argument_path
                    .as_mut()
                    .map(|path| path.push(TypePathStep::Argument(index))),
                _ => argument_path.take().map(drop),
            };
        }
        let descriptor = match cp.get(usize::from(r.u2()?)) {
            Some(C::Utf8(value)) => value.as_str(),
            _ => "",
        };
        let Some((identity, qualifier)) = read_nullability_pairs(&mut r, cp, descriptor)? else {
            continue;
        };
        let nullability = qualifier.nullability;
        if let Some((formal, bound)) = bound {
            if let Some(path) = argument_path
                .filter(|path| !path.is_empty())
                .or_else(|| is_classifier_path.then(Vec::new))
            {
                out.formal_bounds.push(FormalBoundQualifier {
                    formal,
                    bound,
                    qualifier: TypeArgumentQualifier { path, nullability },
                });
            }
            continue;
        }
        if let Some(supertype) = supertype {
            if let Some(path) = argument_path.filter(|path| !path.is_empty()) {
                out.supertype_arguments
                    .push((supertype, TypeArgumentQualifier { path, nullability }));
            }
            continue;
        }
        if !is_classifier_path {
            let Some(path) = argument_path.filter(|path| !path.is_empty()) else {
                continue;
            };
            let qualifier = TypeArgumentQualifier { path, nullability };
            match (target_type, parameter) {
                (FIELD | METHOD_RETURN, _) => {
                    out.arguments.result.push(qualifier);
                    out.inner_member_identities.push(identity);
                }
                (METHOD_FORMAL_PARAMETER, Some(index)) => {
                    let index = usize::from(index);
                    if out.arguments.parameters.len() <= index {
                        out.arguments.parameters.resize(index + 1, Vec::new());
                    }
                    if out.inner_parameter_identities.len() <= index {
                        out.inner_parameter_identities.resize(index + 1, Vec::new());
                    }
                    out.arguments.parameters[index].push(qualifier);
                    out.inner_parameter_identities[index].push(identity);
                }
                _ => {}
            }
            continue;
        }
        match (target_type, parameter) {
            (FIELD | METHOD_RETURN, _) => out.member = Some(nullability),
            (METHOD_FORMAL_PARAMETER, Some(index)) => {
                let index = usize::from(index);
                if out.parameters.len() <= index {
                    out.parameters.resize(index + 1, None);
                }
                out.parameters[index] = Some(nullability);
            }
            _ => {}
        }
    }
    Ok(())
}

/// Skip a `target_info` union (JVMS 4.7.20.1), returning a formal parameter's index.
fn skip_target_info(r: &mut Reader, target_type: u8) -> Result<Option<u8>, ReadError> {
    match target_type {
        // type_parameter_target, formal_parameter_target
        0x00 | 0x01 => {
            r.u1()?;
        }
        METHOD_FORMAL_PARAMETER => return Ok(Some(r.u1()?)),
        // supertype_target, throws_target, catch_target, offset_target
        0x10 | 0x17 | 0x42..=0x46 => {
            r.u2()?;
        }
        // empty_target
        0x13..=0x15 => {}
        // localvar_target
        0x40 | 0x41 => {
            let table_length = r.u2()?;
            r.take(usize::from(table_length) * 6)?;
        }
        // type_argument_target
        0x47..=0x4B => {
            r.u2()?;
            r.u1()?;
        }
        _ => return Err(ReadError::Truncated),
    }
    Ok(None)
}

/// Declaration nullability annotations of each formal parameter
/// (`Runtime*ParameterAnnotations`).
pub(super) fn read_parameter_nullability(
    body: &[u8],
    cp: &[C],
    out: &mut Vec<Option<JavaNullability>>,
    identities: &mut Vec<Option<TypeName>>,
    others: &mut Vec<Vec<TypeName>>,
) -> Result<(), ReadError> {
    let utf8 = |index: u16| match cp.get(index as usize) {
        Some(C::Utf8(value)) => value.as_str(),
        _ => "",
    };
    let mut r = Reader { b: body, i: 0 };
    let parameter_count = r.u1()? as usize;
    out.resize(out.len().max(parameter_count), None);
    others.resize(others.len().max(parameter_count), Vec::new());
    for (slot_index, slot) in out.iter_mut().take(parameter_count).enumerate() {
        let annotation_count = r.u2()?;
        for _ in 0..annotation_count {
            let descriptor = utf8(r.u2()?);
            let recognized = read_nullability_pairs(&mut r, cp, descriptor)?;
            if let Some((identity, qualifier)) = recognized {
                *slot = Some(qualifier.nullability);
                if identities.len() <= slot_index {
                    identities.resize(slot_index + 1, None);
                }
                identities[slot_index] = Some(identity);
            } else {
                others[slot_index].extend(super::descriptor_classifier(descriptor));
            }
        }
    }
    Ok(())
}

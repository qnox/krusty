//! Java result enhancement from overridden declarations.
//!
//! kotlinc enhances a Java member's signature with the nullability of the declarations it overrides
//! (`FirSignatureEnhancement.enhanceReturnType`, whose qualifiers come from
//! `AbstractSignatureParts.computeIndexedQualifiers` and `computeQualifiersForOverride`). A Java
//! result with no nullability qualifier of its own (`T!`) that overrides a result fixed not-null
//! becomes that rigid type: `StringBuilder.toString()` overriding `Any.toString(): String` returns
//! `String`, and `ArrayList<String>.iterator()` overriding `Iterable<E>.iterator(): Iterator<E>`
//! returns `MutableIterator<String>`.
//!
//! The override relation is a fact of the complete member family, so the enhancement happens here,
//! where the core hierarchy has collected that family; providers publish only the declaration's own
//! flexible result ([`ResultEnhancement::Flexible`]).

use super::{override_parameter_types_match, resolution_subtype};
use crate::libraries::{FunctionInfo, FunctionSet, ResultEnhancement};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind};
use krusty_core::enhanced_nullability::enhance_from_overridden;

/// The head nullability qualifier one overridden declaration contributes to an override's result
/// or parameter (`AbstractSignatureParts.nullabilityQualifier`): a nullable type is `NULLABLE`, a
/// flexible one contributes none, and any other type is `NOT_NULL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NullabilityQualifier {
    NotNull,
    Nullable,
}

/// The head qualifier of an overridden declaration's type `ty` as the receiver sees it;
/// `declared_flexible` says the declaration itself publishes that type as Java's flexible one.
pub(super) fn head_qualifier(ty: Ty, declared_flexible: bool) -> Option<NullabilityQualifier> {
    match ty.kind() {
        TyKind::PlatformNullable(_) | TyKind::Error | TyKind::Pending => None,
        TyKind::Nullable(_) => Some(NullabilityQualifier::Nullable),
        _ if declared_flexible => None,
        _ => Some(NullabilityQualifier::NotNull),
    }
}

fn result_qualifier(declaration: &FunctionInfo) -> Option<NullabilityQualifier> {
    head_qualifier(
        declaration.ret.apply(declaration.callable.ret),
        matches!(
            declaration.call_sig.result_enhancement,
            ResultEnhancement::Flexible(_) | ResultEnhancement::MappedFlexible(_)
        ),
    )
}

/// Record the rigid result a flexible declared result (`T!`) is enhanced to, specialized for the
/// receiver like the declared result.
pub(super) fn publish_flexible_result(enhancement: &mut ResultEnhancement, rigid: Ty) {
    *enhancement = match *enhancement {
        ResultEnhancement::None => ResultEnhancement::Flexible(rigid),
        ResultEnhancement::MappedRealization => ResultEnhancement::MappedFlexible(rigid),
        other => other,
    };
}

/// Whether `implementation` and `other` declare the same override slot: the same callable kind,
/// context parameters, suspension and override input types.
fn same_override_slot(
    source: &dyn SymbolSource,
    implementation: &FunctionInfo,
    other: &FunctionInfo,
) -> bool {
    let formals = |function: &FunctionInfo| {
        function
            .generic_sig
            .as_ref()
            .map(|signature| signature.formals.clone())
            .unwrap_or_default()
    };
    other.kind == implementation.kind
        && other.context_count == implementation.context_count
        && other.flags.suspend == implementation.flags.suspend
        && override_parameter_types_match(
            source,
            &other.semantic_params(),
            &formals(other),
            &implementation.semantic_params(),
            &formals(implementation),
        )
}

/// Whether `inherited` is a declaration `implementation` overrides in this receiver-ranked family.
pub(super) fn overrides(
    source: &dyn SymbolSource,
    implementation: &FunctionInfo,
    inherited: &FunctionInfo,
) -> bool {
    inherited.receiver_rank > implementation.receiver_rank
        && same_override_slot(source, implementation, inherited)
        && resolution_subtype(
            source,
            implementation.ret.apply(implementation.callable.ret),
            inherited.ret.apply(inherited.callable.ret),
        )
}

/// Whether the inherited `implementation` and `sibling` meet in one intersection override of the
/// receiver: two declarations of the same slot that the receiver inherits at the same distance
/// from different classifiers. kotlinc's override of such a pair overrides both, so each one's
/// qualifiers enhance the other's flexible Java types: a Java class extending `JB` with
/// `f(String)` and implementing `interface KI { fun f(x: String) }` rejects `null` for `f`, and
/// `LinkedHashMap.put`, inherited from `HashMap` and from its pure `MutableMap`, takes the rigid
/// `MutableMap` parameters.
pub(super) fn intersects(
    source: &dyn SymbolSource,
    implementation: &FunctionInfo,
    sibling: &FunctionInfo,
) -> bool {
    implementation.receiver_rank > 0
        && sibling.receiver_rank == implementation.receiver_rank
        && sibling.callable.owner != implementation.callable.owner
        && same_override_slot(source, implementation, sibling)
}

/// Enhance each flexible Java result that an overridden declaration fixes not-null or nullable.
/// The override's own qualifier is absent (its result is flexible), so kotlinc's covariant
/// selection picks `NOT_NULL` whenever any overridden declaration supplies it, and otherwise
/// `NULLABLE` when one does.
pub(super) fn enhance_overriding_flexible_results(
    source: &dyn SymbolSource,
    functions: &mut FunctionSet,
) {
    let flexible = |enhancement| match enhancement {
        ResultEnhancement::Flexible(rigid) => Some((rigid, ResultEnhancement::NotNull)),
        // The builtin declaration's own result carries no enhancement.
        ResultEnhancement::MappedFlexible(rigid) => Some((rigid, ResultEnhancement::None)),
        _ => None,
    };
    if !functions
        .overloads
        .iter()
        .any(|function| flexible(function.call_sig.result_enhancement).is_some())
    {
        return;
    }
    let declarations = functions.overloads.clone();
    for implementation in &mut functions.overloads {
        let Some((enhanced, enhancement)) = flexible(implementation.call_sig.result_enhancement)
        else {
            continue;
        };
        if !implementation
            .ret
            .apply(implementation.callable.ret)
            .is_platform_nullable()
        {
            continue;
        }
        let overridden = declarations
            .iter()
            .filter(|inherited| overrides(source, implementation, inherited))
            .collect::<Vec<_>>();
        // `NOT_NULL` wins over `NULLABLE`; `Hashtable.get`, overriding only `Map.get(): V?`
        // and Java declarations, returns `V?`.
        let fixed = |qualifier| {
            overridden
                .iter()
                .any(|inherited| result_qualifier(inherited) == Some(qualifier))
        };
        let (enhanced, enhancement) = if fixed(NullabilityQualifier::NotNull) {
            (enhanced, enhancement)
        } else if fixed(NullabilityQualifier::Nullable) {
            (Ty::nullable(enhanced), ResultEnhancement::None)
        } else {
            continue;
        };
        // The marks follow the declared results' shapes, so read both before any substitution. A
        // mapped builtin's declaration takes the builtin's rigid result without the attribute.
        let marks = if enhancement == ResultEnhancement::NotNull {
            overridden
                .iter()
                .map(|inherited| {
                    enhance_from_overridden(
                        declared_result(implementation),
                        declared_result(inherited),
                    )
                    .1
                })
                .fold(crate::libraries::TypeEnhancement::NONE, |marks, next| {
                    marks.union(&next)
                })
        } else {
            crate::libraries::TypeEnhancement::NONE
        };
        crate::trace_compiler!(
            "resolve",
            "enhanced overriding result owner={:?} name={} result={enhanced:?}",
            implementation.callable.owner,
            implementation.callable.name,
        );
        implementation.callable.ret = enhanced;
        if let Some(signature) = &mut implementation.generic_sig {
            signature.ret = enhanced;
        }
        implementation.call_sig.result_enhancement = enhancement;
        implementation.callable.enhanced_result.marks = marks;
    }
}

/// A declaration's result as it declares it, over its own and its owner's type parameters: a
/// receiver's type arguments have not replaced a Java type-parameter use, whose flexibility the
/// enhancement reads.
fn declared_result(function: &FunctionInfo) -> Ty {
    match &function.callable.enhanced_result.declared {
        Some((_, declared)) => *declared,
        None => function.generic_sig.as_ref().map_or_else(
            || function.ret.apply(function.callable.ret),
            |signature| signature.ret,
        ),
    }
}

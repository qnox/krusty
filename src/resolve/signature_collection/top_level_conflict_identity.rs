//! Kotlin overload shape of one top-level callable.
//!
//! Type-parameter arity is part of that shape, so `fun <T> f(): Int` and `fun f(): Int` stay
//! independent declarations. An equal physical JVM signature is a platform fact diagnosed after
//! representation, not a resolver conflict.

use std::hash::{Hash, Hasher};

use super::*;

impl SymbolTable {
    /// Register one extension property, exempting only the exact expect/actual pair from the
    /// otherwise shared signature-conflict check.
    pub(super) fn register_top_level_extension_property(
        &mut self,
        key: (Ty, String),
        signature: ExtPropSig,
        span: Span,
        diags: &mut DiagSink,
    ) {
        let overloads = self.ext_props.entry(key.clone()).or_default();
        let fragments = &self.source_fragments;
        let conflicts = overloads.iter().any(|existing| {
            existing.package == signature.package
                && extension_property_headers_alpha_equivalent(existing, &signature)
                && !(existing.visibility.is_private()
                    && signature.visibility.is_private()
                    && existing.source.0 != signature.source.0)
                && !existing
                    .stable_declaration
                    .zip(signature.stable_declaration)
                    .is_some_and(|(left, right)| {
                        fragments.replacing_actual(left) == Some(right)
                            || fragments.replacing_actual(right) == Some(left)
                    })
        });
        if conflicts {
            diags.error(
                span,
                format!(
                    "krusty: conflicting extension property '{}' (same erased receiver)",
                    key.1
                ),
            );
        } else {
            overloads.push(signature);
        }
    }
}

/// Order- and duplicate-independent set of normalized context parameter types.
///
/// Kotlin treats `context(a: A, b: B)` as conflicting with `context(b: B, a: A)` and
/// `context(a: A, a2: A)` as conflicting with `context(a: A)`, while keeping context
/// parameters distinct from ordinary value parameters (`context(a: A) fun f()` vs `fun f(a: A)`).
#[derive(Clone, Debug)]
struct ContextParamSet(Vec<Ty>);

impl ContextParamSet {
    fn from_iter_dedup(iter: impl IntoIterator<Item = Ty>) -> Self {
        let mut items = Vec::new();
        for ty in iter {
            if !items.contains(&ty) {
                items.push(ty);
            }
        }
        Self(items)
    }
}

impl PartialEq for ContextParamSet {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.0.iter().all(|ty| other.0.contains(ty))
    }
}

impl Eq for ContextParamSet {}

impl Hash for ContextParamSet {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.len().hash(state);
        let mut combined = 0u64;
        for ty in &self.0 {
            let mut hasher = crate::fx_hash::FxHasher::default();
            ty.hash(&mut hasher);
            combined ^= hasher.finish();
        }
        combined.hash(state);
    }
}

/// Declaration identity used to decide Kotlin `conflicting overloads`.
///
/// This is not a backend descriptor key. Generic arguments, nullability, function shapes, and
/// value-class identities stay intact, and the type-parameter count stays even when a parameter
/// appears only in the result.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::resolve) struct TopLevelFunctionConflictKey {
    package: TypeName,
    receiver: Option<Ty>,
    name: String,
    context_params: ContextParamSet,
    params: Vec<Ty>,
    /// A `vararg` parameter is not its array: `f(vararg x: Int)` and `f(x: IntArray)` coexist.
    vararg_index: Option<usize>,
    formal_bounds: Vec<(u32, Vec<Ty>)>,
    type_parameter_count: usize,
    /// A `@LowPriorityInOverloadResolution` declaration conflicts only with another one: it yields
    /// to an ordinary declaration of its shape instead of clashing with it.
    low_priority: bool,
}

impl TopLevelFunctionConflictKey {
    pub(in crate::resolve) fn from_signature(
        signature: &Signature,
        name: String,
        declared_type_parameter_count: usize,
    ) -> Option<Self> {
        let declared_receiver = signature
            .generic_sig
            .as_ref()
            .and_then(|generic| generic.receiver)
            .or(signature.source_receiver);
        let (formals, formal_bounds, all_params): (_, _, &[Ty]) =
            match signature.generic_sig.as_ref() {
                Some(generic) => (
                    generic.formals.as_slice(),
                    generic.formal_bounds.as_slice(),
                    generic.params.as_slice(),
                ),
                None => (&[], &[], signature.params.as_slice()),
            };
        let context_count = signature.context_count.min(all_params.len());
        let (context_params, value_params) = all_params.split_at(context_count);
        let shape = ConflictShape {
            formals,
            formal_bounds,
            context_params,
            params: value_params,
            vararg_index: signature
                .vararg_index
                .and_then(|index| index.checked_sub(context_count)),
            receiver: declared_receiver,
            annotations: &signature.annotations,
        };
        Self::from_shape(
            signature.package,
            name,
            shape,
            declared_type_parameter_count,
        )
    }

    /// The overload shape of a constructor in its package scope: a callable named by its class or
    /// typealias whose formals are that declaration's own.
    pub(in crate::resolve) fn from_constructor(
        package: TypeName,
        name: String,
        signature: &crate::libraries::GenericSig,
        member: &crate::libraries::LibraryMember,
    ) -> Option<Self> {
        Self::from_shape(
            package,
            name,
            ConflictShape {
                formals: &signature.formals,
                formal_bounds: &signature.formal_bounds,
                context_params: &[],
                params: &signature.params,
                vararg_index: member.call_sig.vararg_index,
                receiver: None,
                annotations: &member.annotations,
            },
            signature.formals.len(),
        )
    }

    fn from_shape(
        package: TypeName,
        name: String,
        shape: ConflictShape<'_>,
        declared_type_parameter_count: usize,
    ) -> Option<Self> {
        let ConflictShape {
            formals,
            formal_bounds,
            context_params,
            params,
            vararg_index,
            receiver: declared_receiver,
            annotations,
        } = shape;
        if context_params
            .iter()
            .chain(params.iter())
            .any(|parameter| parameter.contains_error())
        {
            return None;
        }
        // Canonicalize only declaration-owned type-parameter names so alpha-equivalent
        // declarations still conflict.
        // Type-use annotations do not distinguish overloads.
        let normalize = |ty| {
            crate::types::ty_without_type_use_annotations(crate::types::ty_canonicalize_params(
                ty, formals,
            ))
        };
        let formal_bounds = formal_bounds
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                // A formal that did not survive as a symbolic type parameter still counts toward
                // arity below; it cannot be mentioned by a value parameter.
                let Some(formal) = formals.get(*index) else {
                    return false;
                };
                context_params
                    .iter()
                    .copied()
                    .chain(params.iter().copied())
                    .chain(declared_receiver)
                    .any(|ty| crate::types::ty_mentions_param(ty, std::slice::from_ref(formal)))
            })
            .map(|(index, bounds)| {
                (
                    index as u32,
                    bounds.iter().copied().map(normalize).collect(),
                )
            })
            .collect();
        let receiver = match declared_receiver {
            Some(receiver) if receiver.contains_error() => return None,
            Some(receiver) => Some(normalize(receiver)),
            None => None,
        };
        Some(Self {
            package,
            receiver,
            name,
            context_params: ContextParamSet::from_iter_dedup(
                context_params.iter().copied().map(normalize),
            ),
            params: params.iter().copied().map(normalize).collect(),
            vararg_index,
            formal_bounds,
            type_parameter_count: declared_type_parameter_count,
            low_priority:
                crate::resolve::scope_constructor_candidates::is_low_priority_in_overload_resolution(
                    annotations,
                ),
        })
    }
}

/// The parts of a callable signature that decide its overload identity.
struct ConflictShape<'a> {
    formals: &'a [crate::types::TyParamName],
    formal_bounds: &'a [Vec<Ty>],
    context_params: &'a [Ty],
    params: &'a [Ty],
    vararg_index: Option<usize>,
    receiver: Option<Ty>,
    annotations: &'a [TypeName],
}

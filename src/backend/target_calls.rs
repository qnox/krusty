//! The calls a target realizes itself in an emitted file's IR, and the facts it is handed to do so.
//!
//! The target never reaches back into the semantic provider: the common preparation resolves,
//! before the handoff, which external callees are the declarations the target realizes, and the
//! target's rewrite works from those identities and the checked classifier facts alone.

use super::CommonIrPreparationError;
use super::{BackendClassifierSource, DependencyCallableSignature};
use crate::fir::ExternalCallableId;
use crate::fx_hash::HashSet;
use crate::ir::{Callee, IrExpr, IrFile};
use crate::libraries::SemanticPlatform;
use crate::types::TypeName;

/// What a target's call rewrite is given.
pub struct TargetCallFacts<'a> {
    /// The external callees of the file that are exactly `kotlinx.cinterop.typeOf`.
    pub type_of_targets: &'a [ExternalCallableId],
    /// The external callees of the file that are `kotlin.reflect.typeOf`.
    pub reflect_type_of_targets: &'a [ExternalCallableId],
    /// The stdlib declarations a `typeOf` is built with, when the platform declares them all.
    pub ktype_construction: Option<&'a crate::ir::KTypeConstruction>,
    /// The dependency properties of the file that are exactly `kotlin.reflect.KType.arguments`.
    pub ktype_arguments_targets: &'a [crate::fir::ExternalPropertyId],
    /// The stdlib constructor that builds a `KType`'s `arguments` from variance codes and types,
    /// selected once by exact signature; absent where the platform's stdlib declares no such class.
    pub projection_list: Option<&'a crate::ir::IrRuntimeConstruction>,
    pub classifiers: &'a dyn BackendClassifierSource,
}

/// A target's rewrite of the calls it realizes itself in an emitted file's IR. An `Err` is a
/// diagnostic of the program ([`CommonIrPreparationError::Decline`]) or a failed invariant.
pub type TargetCallRealization =
    fn(&mut IrFile, &TargetCallFacts<'_>) -> Result<(), CommonIrPreparationError>;

/// The objects a target's rewritten calls read once their type arguments are the classes given:
/// what the dependency closure roots for them.
pub type TargetBoundObjects = fn(&dyn BackendClassifierSource, &[TypeName]) -> Vec<TypeName>;

/// The constructors a target's rewrites build for the calls it realizes itself, by exact
/// declaration: what the dependency closure roots, with the hierarchy of each, for a library body
/// that makes one of those calls. A body's serialized inventory cannot name them because only the
/// rewrite introduces them.
#[derive(Clone, Copy)]
pub struct TargetAddedConstructors {
    /// Whether `callee` is a call the target rewrites into a construction of these constructors.
    pub rewrites: fn(&crate::libraries::ExternalCallableRealization) -> bool,
    /// The constructors those rewrites build.
    pub constructors: fn(Option<&crate::ir::IrRuntimeConstruction>) -> Vec<ExternalCallableId>,
}

impl TargetAddedConstructors {
    /// The constructors the rewrites build, selected by exact signature from `source`: the one
    /// answer the checked body graph freezes the edges of and the dependency closure roots.
    pub fn selected_constructors(
        &self,
        source: &dyn crate::symbol_source::SymbolSource,
    ) -> Vec<ExternalCallableId> {
        let projection_list = crate::resolve::ktype_selection::selected_projection_list(source)
            .map(|construction| crate::ir::IrRuntimeConstruction {
                classifier: construction.classifier,
                constructor: construction.constructor,
                parameters: construction.parameters.to_vec(),
            });
        (self.constructors)(projection_list.as_ref())
    }
}

/// What a target does with the calls it realizes itself: the rewrite of an emitted file's IR, the
/// objects its rewritten calls read, and the constructors its rewrites build.
#[derive(Clone, Copy)]
pub struct TargetCalls {
    pub realize: TargetCallRealization,
    /// Absent where the target's rewritten calls read no object.
    pub bound_objects: Option<TargetBoundObjects>,
    /// Absent where the target's rewrites build no constructor a library body's inventory
    /// cannot name.
    pub added_constructors: Option<TargetAddedConstructors>,
}

/// Whether `realization` is exactly the getter of `kotlin.reflect.KType.arguments`.
pub fn is_ktype_arguments_getter(
    realization: &crate::libraries::ExternalCallableRealization,
) -> bool {
    realization.declaration_owner
        == Some(crate::types::SemanticCallableOwner::Classifier(
            crate::types::type_name("kotlin/reflect/KType"),
        ))
        && realization.callable.params.is_empty()
        && matches!(&*realization.callable.name, "arguments" | "<get-arguments>")
}

/// Whether `realization` is exactly `kotlinx.cinterop.typeOf`.
pub fn is_type_of(realization: &crate::libraries::ExternalCallableRealization) -> bool {
    realization.declaration_owner.is_some_and(|owner| {
        DependencyCallableSignature {
            owner,
            name: &realization.callable.name,
            kind: realization.kind,
            parameters: &realization.callable.params,
            result: realization.callable.ret,
            declaration: realization.declaration_signature.as_ref(),
        }
        .is_cvariable_type_of()
    })
}

/// The external callees `ir` calls that are exactly `kotlinx.cinterop.typeOf`.
pub fn type_of_targets(ir: &IrFile, provider: &dyn SemanticPlatform) -> Vec<ExternalCallableId> {
    let mut seen = HashSet::default();
    let mut targets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Call { callee, .. } = expression else {
            continue;
        };
        let Callee::External { target, .. } = &**callee else {
            continue;
        };
        if !seen.insert(*target) {
            continue;
        }
        if provider
            .external_callable(*target)
            .is_some_and(|realization| is_type_of(&realization))
        {
            targets.push(*target);
        }
    }
    targets
}

/// The dependency properties `ir` reads that are exactly `kotlin.reflect.KType.arguments`.
pub fn ktype_arguments_targets(
    ir: &IrFile,
    provider: &dyn SemanticPlatform,
) -> Vec<crate::fir::ExternalPropertyId> {
    let mut seen = HashSet::default();
    let mut targets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Checked(operation) = expression else {
            continue;
        };
        let crate::ir::IrCheckedOperation::ExternalPropertyRead { target, .. } = &**operation
        else {
            continue;
        };
        if !seen.insert(*target) {
            continue;
        }
        let Some(property) = provider.external_property(*target) else {
            continue;
        };
        let reads_arguments = &*property.name == "arguments"
            && provider
                .external_callable(property.getter)
                .and_then(|getter| getter.declaration_owner)
                == Some(crate::types::SemanticCallableOwner::Classifier(
                    crate::types::type_name("kotlin/reflect/KType"),
                ));
        if reads_arguments {
            targets.push(*target);
        }
    }
    targets
}

/// The external callees `ir` calls that are `kotlin.reflect.typeOf`, which the compiler realizes
/// as an operation of its own.
pub fn reflect_type_of_targets(
    ir: &IrFile,
    callables: &super::CheckedBackendCallables,
) -> Vec<ExternalCallableId> {
    let mut seen = HashSet::default();
    let mut targets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Call { callee, .. } = expression else {
            continue;
        };
        let Callee::External { target, .. } = &**callee else {
            continue;
        };
        if seen.insert(*target)
            && callables.callable(*target).is_some_and(|fact| {
                fact.compiler_operation() == Some(super::BackendCompilerIntrinsic::TypeOf)
            })
        {
            targets.push(*target);
        }
    }
    targets
}

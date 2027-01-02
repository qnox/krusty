//! The JVM shape of a member of this module that the backend knows only through checked facts,
//! such as an interface default a class inherits from another file.
//!
//! The declaring file's value-class pass names and erases the member itself. A forwarder emitted
//! elsewhere spells the same member from its declared signature, against the value classes the IR
//! already knows (`IrFile::value_class_underlying_name`), so both sides agree on kotlinc's hashed
//! name and carrier descriptor.

use super::member_names::{module_call_jvm_name, vc_mangle, ModuleCallOwner, ModuleCallSignature};
use super::{erase, Under};
use crate::bridge_adaptations::ValueClassAdapter;
use krusty::fir::ResolvedInheritedDefault;
use krusty::ir::{IrFile, IrModuleCallable};
use krusty::types::{Ty, TypeName};

/// Whether `@JvmName` writes `callable`'s JVM name, which value-class mangling then leaves alone.
pub(super) fn writes_jvm_name(callable: &IrModuleCallable) -> bool {
    callable
        .annotations
        .iter()
        .any(|annotation| annotation.identity == krusty::types::wk::jvm_name())
}

/// The same for a function this file declares.
pub(super) fn declares_jvm_name(annotations: &krusty::ir::DeclarationAnnotations) -> bool {
    annotations
        .applications()
        .any(|annotation| annotation.internal == krusty::types::wk::jvm_name())
}

/// Mangle a cross-file virtual call unless `@JvmName` already wrote the target's JVM name.
pub(super) fn mangle_virtual_call_if_unwritten(
    callables: &krusty::fx_hash::HashMap<krusty::fir::CallableId, IrModuleCallable>,
    module_target: Option<krusty::fir::CallableId>,
    name: &mut String,
    params: &[Ty],
    ret: &Ty,
    under: &(impl super::member_names::ValueClassNames + ?Sized),
    suspend: bool,
) {
    let written = module_target
        .and_then(|target| callables.get(&target))
        .is_some_and(writes_jvm_name);
    if !written {
        *name = super::member_names::vc_mangle_once(name, params, ret, under, false, suspend);
    }
}

/// kotlinc's JVM name for the member: `base`, with the value-class hash when its declared
/// signature mentions a value class, spelled as the declaring file spells it.
pub(crate) fn module_member_jvm_name(
    ir: &IrFile,
    base: &str,
    params: &[Ty],
    ret: &Ty,
    is_suspend: bool,
) -> String {
    vc_mangle(base, params, ret, ir, false, is_suspend)
}

/// The JVM name a sibling call uses to enter the selected member's default bridge.
pub(crate) fn module_member_default_stub_name(
    ir: &IrFile,
    callable: &IrModuleCallable,
    base: &str,
) -> String {
    module_call_jvm_name(
        ModuleCallSignature {
            name: base,
            parameters: &callable.parameters,
            type_parameters: &callable.type_parameters,
            result: &callable.result,
            suspend: callable.is_suspend(),
            written: writes_jvm_name(callable),
        },
        ModuleCallOwner {
            value_class_member: callable
                .owner
                .is_some_and(|owner| ir.is_value_class_name(owner)),
            file: false,
            module_default_call: true,
            semantic_default: true,
        },
        ir,
    )
    .0
}

/// The static a value class realizes an inherited member's box entry with, which kotlinc's
/// value-class lowering names like any member's replacement: the entry's own name when value-class
/// mangling already gave it a hash (`takes-LzhfEcQ`), otherwise `name-impl`. `declared` is the
/// member's name before mangling and `entry` its JVM name on the box.
pub(crate) fn inherited_member_impl_name(declared: &str, entry: &str) -> String {
    if entry == declared {
        format!("{declared}-impl")
    } else {
        entry.to_string()
    }
}

/// The type a declared parameter or result occupies in the member's JVM descriptor: a value class
/// is its carrier, as the declaring file's value-class pass lowers it; any other type is unchanged.
pub(crate) fn module_member_carrier(ir: &IrFile, ty: Ty) -> Ty {
    let mut declarations = Under::default();
    let mut pending = Vec::new();
    krusty::ir::referenced_classifiers::collect_classifier_names(ty, &mut pending);
    while let Some(classifier) = pending.pop() {
        if declarations.contains_key(&classifier) {
            continue;
        }
        let Some(underlying) = super::boxed_value_class_underlying(ir, classifier) else {
            continue;
        };
        declarations.insert(
            classifier,
            underlying.scalar_value_repr().unwrap_or(underlying),
        );
        krusty::ir::referenced_classifiers::collect_classifier_names(underlying, &mut pending);
    }
    erase(&ty, &declarations)
}

/// The JVM name and descriptor of the member a class declares with this signature: the forwarder of
/// an interface member it supplies by delegation, or a property's accessor.
pub(crate) fn member_entry(
    ir: &IrFile,
    name: &str,
    params: &[Ty],
    ret: &Ty,
    suspend: bool,
) -> (String, String) {
    let physical =
        |ty: Ty| module_member_carrier(ir, super::representation::parameter_bound_underlying(ty));
    let parameters = params.iter().map(|&ty| physical(ty)).collect::<Vec<_>>();
    (
        module_member_jvm_name(ir, name, params, ret, suspend),
        krusty::jvm::names::method_descriptor(&parameters, physical(*ret)),
    )
}

/// The parameter and result types a forwarder to an inherited member declares: the carriers of a
/// member this module declares elsewhere, as its declaring file's value-class pass lowers them, or
/// the recorded physical types of a dependency's member. kotlinc's forwarders declare, guard and
/// annotate the lowered member, so a value-class parameter or result is its carrier throughout,
/// whichever module declares the member or the value class.
pub(crate) struct ForwardedMemberTypes {
    pub(crate) physical_params: Vec<Ty>,
    pub(crate) physical_ret: Ty,
    pub(crate) semantic_params: Vec<Ty>,
    pub(crate) semantic_ret: Ty,
    /// Per parameter, the value class a supertype substitution carries unboxed there: the
    /// realization boxes it into the inherited declaration's erased slot.
    pub(crate) value_class_params: Vec<Option<ValueClassAdapter>>,
    /// The value class a substitution carries unboxed in the result: the realization unboxes the
    /// inherited declaration's erased result.
    pub(crate) value_class_ret: Option<ValueClassAdapter>,
    /// The scalar carrier of the member's Kotlin result, where the member returns its wrapper: a
    /// declaration it overrides returns a reference, or a substitution makes a type parameter a
    /// scalar.
    pub(crate) boxed_scalar_ret: Option<Ty>,
}

/// The wrapper class of the scalar `carrier`, when the member's slot holds a reference.
fn scalar_wrapper(carrier: Ty, reference_slot: bool) -> Option<Ty> {
    (reference_slot && !krusty::jvm::method_descriptors::jvm_declared_ty(&carrier).is_reference())
        .then(|| krusty::jvm::jvm_class_map::wrapper_type_name(carrier))
        .flatten()
        .map(Ty::obj_name)
}

/// The physical parameters that correspond to source-semantic parameters of a dependency member.
///
/// A normalized suspend member deliberately retains the classfile's trailing CPS `Continuation`
/// in `physical_params`, while `params` contains only source parameters. The forwarder emitters add
/// that CPS parameter themselves, together with its synthetic identity and nullability, so remove
/// exactly that declared ABI tail here. This is not an arity fallback: every remaining physical
/// parameter must still correspond one-for-one with a semantic parameter, preserving value-class
/// carriers that differ from their source types.
fn dependency_source_physical_params<'a>(
    physical: &'a [Ty],
    semantic: &[Ty],
    suspend: bool,
) -> &'a [Ty] {
    let source = if suspend {
        let (continuation, source) = physical
            .split_last()
            .expect("a normalized suspend member publishes its CPS continuation");
        assert_eq!(
            continuation.non_null().obj_internal(),
            Some(krusty::types::wk::continuation()),
            "a normalized suspend member ends its physical parameters with Continuation"
        );
        source
    } else {
        physical
    };
    assert_eq!(
        source.len(),
        semantic.len(),
        "a normalized dependency member publishes one source physical type per semantic parameter"
    );
    source
}

pub(crate) fn forwarded_member_types(
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    default: &krusty::fir::ResolvedInheritedDefault,
) -> ForwardedMemberTypes {
    let declaration = match &default.body {
        krusty::fir::InheritedDefaultBody::Module => {
            // A function's descriptor erases a type-parameter parameter to its bound.
            let function = matches!(default.name, krusty::fir::InheritedMemberName::Function(_));
            let carrier = module_member_carrier(ir, default.result);
            let boxed = scalar_wrapper(
                carrier,
                !default.suspend
                    && default.overridden_results.iter().any(|&overridden| {
                        crate::override_results::scalar_over_reference(default.result, overridden)
                    }),
            );
            return ForwardedMemberTypes {
                physical_params: default
                    .parameters
                    .iter()
                    .map(|ty| match ty.ty_param_bound() {
                        Some(bound) if function => bound.non_null(),
                        _ => *ty,
                    })
                    .map(|ty| module_member_carrier(ir, ty))
                    .collect(),
                physical_ret: boxed.unwrap_or(carrier),
                semantic_params: default
                    .parameters
                    .iter()
                    .map(|ty| module_member_carrier(ir, *ty))
                    .collect(),
                semantic_ret: boxed.unwrap_or_else(|| semantic_result(ir, default)),
                value_class_params: vec![None; default.parameters.len()],
                value_class_ret: None,
                boxed_scalar_ret: boxed.map(|_| carrier),
            };
        }
        krusty::fir::InheritedDefaultBody::DependencyInterfaceMethod(declaration)
        | krusty::fir::InheritedDefaultBody::DependencyHolder(declaration) => *declaration,
        krusty::fir::InheritedDefaultBody::JavaDefaultMethod => {
            unreachable!("a Java default method has no Kotlin forwarder")
        }
    };
    let shape = callables
        .callable_declaration(declaration)
        .expect("an inherited dependency default has frozen backend facts");
    let boxed = (!default.suspend)
        .then(|| {
            crate::override_results::external_boxed_result(callables, declaration, default.result)
                .expect("an inherited dependency default has frozen backend facts")
        })
        .flatten()
        .and_then(|scalar| scalar_wrapper(scalar, true).map(|wrapper| (scalar, wrapper)));
    let physical_params = dependency_source_physical_params(
        &shape.physical_params,
        &default.parameters,
        default.suspend,
    );
    ForwardedMemberTypes {
        physical_params: physical_params.to_vec(),
        physical_ret: boxed.map_or(shape.physical_ret, |(_, wrapper)| wrapper),
        semantic_params: default
            .parameters
            .iter()
            .map(|ty| module_member_carrier(ir, *ty))
            .collect(),
        semantic_ret: boxed.map_or_else(|| semantic_result(ir, default), |(_, wrapper)| wrapper),
        value_class_params: vec![None; default.parameters.len()],
        value_class_ret: None,
        boxed_scalar_ret: boxed.map(|(scalar, _)| scalar),
    }
}

/// The result a forwarder declares: the carrier of a value class, as the lowered member returns it,
/// except a `suspend` member's, which travels boxed as its continuation's type argument
/// (`Continuation<? super Id>`).
fn semantic_result(ir: &IrFile, default: &krusty::fir::ResolvedInheritedDefault) -> Ty {
    if default.suspend {
        default.result
    } else {
        module_member_carrier(ir, default.result)
    }
}

/// The value class the classifier's applied supertype substitutes where the declaration has
/// another type (`T` of `I<T>` taken as `Z` for `I<Z>`).
fn substituted_value_class(ir: &IrFile, declared: &Ty, applied: &Ty) -> Option<TypeName> {
    if declared == applied {
        return None;
    }
    applied
        .non_null()
        .obj_internal()
        .filter(|&classifier| ir.is_value_class_name(classifier))
}

/// Whether the classifier's applied supertype substitutes a value class into the inherited
/// member's signature. kotlinc's fake override then has a value-class signature of its own: it is
/// named by that signature (`foo-<hash>`) and takes the carriers, and the declaration's own JVM
/// name and erased descriptor become a bridge to it. A suspend member keeps its declared CPS
/// shape.
pub(crate) fn substitutes_value_class(ir: &IrFile, default: &ResolvedInheritedDefault) -> bool {
    !default.suspend
        && default
            .parameters
            .iter()
            .zip(default.applied_parameters.iter())
            .chain(std::iter::once((&default.result, &default.applied_result)))
            .any(|(declared, applied)| substituted_value_class(ir, declared, applied).is_some())
}

/// The parameter and result types the classifier's own realization of an inherited member
/// declares: [`forwarded_member_types`] where the applied supertype leaves a position as declared,
/// and the substituted type where it does not (`f(value: String): String` for `I<String>`). A
/// substituted result whose declaration erases to a reference keeps a reference: kotlinc boxes it
/// (`Integer f(int)` for `I<Int>`) so it still overrides the declaration's erased result. A
/// substituted value class is its carrier (`foo-<hash>(I)` for `I<Z>`), result included: the
/// realization boxes and unboxes it across the declaration's erased slots.
pub(crate) fn specialized_member_types(
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    default: &ResolvedInheritedDefault,
) -> ForwardedMemberTypes {
    let declared = forwarded_member_types(ir, callables, default);
    let module = matches!(default.body, krusty::fir::InheritedDefaultBody::Module);
    let semantic = |ty: Ty| {
        if module {
            module_member_carrier(ir, ty)
        } else {
            ty
        }
    };
    let physical = |ty: Ty| match ty.ty_param_bound() {
        Some(bound) => bound.non_null(),
        None => ty,
    };
    // A substituted value class takes its carrier whichever module declares the member; the
    // carrier of a boxed representation (`Z?` over a primitive) is the box itself, which crosses
    // the erased slot as it is.
    // An unsigned integer names its own scalar carrier, which crosses that slot as its class.
    let carried = |declared: &Ty, applied: Ty| {
        let value_class = substituted_value_class(ir, declared, &applied)?;
        let carrier = module_member_carrier(ir, applied);
        let adapter = (carrier.is_jvm_scalar()
            || carrier.non_null().obj_internal() != Some(value_class))
        .then(|| ValueClassAdapter::new(value_class, applied.is_nullable()));
        Some((carrier, adapter))
    };
    let mut types = ForwardedMemberTypes {
        physical_params: Vec::with_capacity(declared.physical_params.len()),
        physical_ret: declared.physical_ret,
        semantic_params: Vec::with_capacity(declared.semantic_params.len()),
        semantic_ret: declared.semantic_ret,
        value_class_params: Vec::with_capacity(declared.semantic_params.len()),
        value_class_ret: None,
        boxed_scalar_ret: declared.boxed_scalar_ret,
    };
    for (index, (declared_ty, applied)) in default
        .parameters
        .iter()
        .zip(default.applied_parameters.iter())
        .enumerate()
    {
        if declared_ty == applied {
            types.physical_params.push(declared.physical_params[index]);
            types.semantic_params.push(declared.semantic_params[index]);
            types.value_class_params.push(None);
        } else if let Some((carrier, adapter)) = carried(declared_ty, *applied) {
            types.physical_params.push(carrier);
            types.semantic_params.push(carrier);
            types.value_class_params.push(adapter);
        } else {
            let applied = semantic(*applied);
            types.physical_params.push(physical(applied));
            types.semantic_params.push(applied);
            types.value_class_params.push(None);
        }
    }
    if let Some((carrier, adapter)) = carried(&default.result, default.applied_result) {
        types.physical_ret = carrier;
        types.semantic_ret = carrier;
        types.value_class_ret = adapter;
    } else if default.result != default.applied_result {
        let applied = semantic(default.applied_result);
        let erased = krusty::jvm::method_descriptors::jvm_declared_ty(&declared.physical_ret);
        let realized = physical(applied);
        let boxed = scalar_wrapper(realized, erased.is_reference());
        types.physical_ret = boxed.unwrap_or(realized);
        types.semantic_ret = boxed.unwrap_or(applied);
        types.boxed_scalar_ret = boxed.map(|_| realized);
    }
    types
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suspend_dependency_keeps_its_source_carrier_and_drops_only_the_cps_tail() {
        let semantic = Ty::obj("fixture/Ticket");
        let continuation = Ty::obj("kotlin/coroutines/Continuation");
        let physical = [Ty::Int, continuation];
        let source = dependency_source_physical_params(&physical, &[semantic], true);

        assert_eq!(source, &[Ty::Int]);
    }

    #[test]
    #[should_panic(expected = "publishes one source physical type per semantic parameter")]
    fn a_dependency_member_without_a_complete_physical_shape_is_rejected() {
        dependency_source_physical_params(&[], &[Ty::Int], false);
    }
}

//! The boxed result kotlinc gives a scalar result over a reference-returning overridden slot.
//!
//! kotlinc's JVM signature mapper boxes a function's scalar result when any declaration it
//! overrides returns something else (`forceBoxedReturnTypeOnOverride`): `override fun next(): Int`
//! of `Iterator<T>.next(): T` is `next()Ljava/lang/Integer;`, and so is `invoke` of a
//! `() -> Int` object. The override's own JVM result is the wrapper, so its body boxes once, a call
//! through the class unboxes, and the bridge to the erased declaration returns the box as it is.
//!
//! The Kotlin declaration still returns the semantic scalar type, and common IR keeps saying so:
//! its function result, its returns and its calls are untouched. The
//! question is one of JVM representation alone ([`scalar_over_reference`]): does the override's
//! result map to an unboxed scalar where an overridden slot maps to a reference? This pass answers
//! it from the exact override edges and records the choice in [`OverrideResults`], keyed by
//! function, and the descriptors and the emitter read it there. A declaration of another file is
//! answered from the overridden results its module record carries, so a caller or a subclass in any
//! file agrees with the declaring one.

use krusty::fx_hash::{HashMap, HashSet};

use crate::backend::SkipReason;
use krusty::fir::{CallableId, ExternalCallableId, PropertyId};
use krusty::ir::{Callee, ExprId, FunId, IrExpr, IrFile};
use krusty::jvm::physical_type::ir_ty_to_jvm;
use krusty::types::{Ty, TypeName};

/// The functions of this file whose scalar result is carried in its wrapper class on the JVM.
#[derive(Default)]
pub(crate) struct OverrideResults {
    boxed: HashSet<FunId>,
    /// Value-class member calls the value-class pass realized as a static call of a boxed
    /// member's `-impl`, with the scalar result each reads out of the wrapper.
    static_member_calls: HashMap<ExprId, Ty>,
    /// The properties of this file whose getter result is the wrapper of their scalar JVM type,
    /// by checked identity and by their place among the owning class's properties.
    boxed_properties: HashSet<PropertyId>,
    boxed_members: HashSet<(TypeName, u32)>,
    /// Realized `super` calls of a boxed getter or delegation forwarder, with the scalar type each
    /// reads out of the box.
    boxed_super_calls: HashMap<ExprId, Ty>,
    /// The overrides whose generic signature follows an overridden collection declaration's
    /// policy (`containsAll(Collection<?>)`).
    pub(super) collection_signatures:
        crate::collection_override_signatures::CollectionOverrideSignatures,
    /// `MutableCollection.remove` overrides whose `int`-carried parameter is boxed on the JVM.
    pub(super) collection_boxed_parameters:
        crate::collection_boxed_parameters::CollectionBoxedParameters,
    /// The interfaces whose `$default` stubs are statics of their `$DefaultImpls` holder.
    pub(super) default_stub_holders: crate::default_stub_holders::DefaultStubHolders,
}

/// Whether a declaration result of `ty` maps to an unboxed JVM scalar of its own. An unsigned type
/// is a value class, whose override result follows the value-class representation instead.
fn scalar_result(ty: Ty) -> bool {
    !ty.is_unsigned() && !ty.is_ty_param() && ir_ty_to_jvm(&ty).is_jvm_scalar()
}

/// Whether an override whose result is `implementation` returns an unboxed JVM scalar where the
/// overridden slot, declared with the unapplied `overridden`, returns a reference. kotlinc then
/// declares the override with the scalar's wrapper (`forceBoxedReturnTypeOnOverride`).
pub(crate) fn scalar_over_reference(implementation: Ty, overridden: Ty) -> bool {
    scalar_result(implementation) && !scalar_result(overridden)
}

/// The overridden results of `target`'s method that its scalar result returns as the wrapper over:
/// each one needs a bridge from its erased slot (see [`scalar_over_reference`]). A suspend method
/// returns `Object` through its continuation contract instead.
pub(crate) fn sam_results_boxed_over(
    target: &krusty::ir::IrSamTarget,
) -> impl Iterator<Item = Ty> + '_ {
    target
        .overridden_results
        .iter()
        .copied()
        .filter(move |&overridden| {
            !target.suspend && scalar_over_reference(target.declared_result, overridden)
        })
}

/// The declared results of the method a class implementing `target`'s interface writes, or of a
/// declaration it overrides, that the method's scalar result returns as the wrapper over: each one
/// needs a bridge from its erased slot. The method is the interface's own view of the abstract
/// member, so `Child : Parent<Int>` implements `apply` returning `Integer` over `Parent`'s `T`.
pub(crate) fn sam_interface_results_boxed_over(
    target: &krusty::ir::IrSamTarget,
) -> impl Iterator<Item = Ty> + '_ {
    std::iter::once(target.declared_result)
        .chain(target.overridden_results.iter().copied())
        .filter(move |&overridden| {
            !target.suspend && scalar_over_reference(target.interface_result, overridden)
        })
}

/// The declarations of `target`'s override family, other than its own method, whose parameters
/// the interface method's slots are adapted or bridged to: the ones a module or a dependency
/// declares, or a function type's `invoke`, with the method's arity. `LambdaMetafactory` adaptation and the bridges of both
/// SAM realizations read this one set.
pub(crate) fn sam_family_frames(
    target: &krusty::ir::IrSamTarget,
) -> impl Iterator<Item = &krusty::ir::IrSamMethodFrame> {
    target.dispatch_methods.iter().filter(|frame| {
        matches!(
            frame.method,
            Some(
                krusty::ir::IrSamMethod::Module(_)
                    | krusty::ir::IrSamMethod::External(_)
                    | krusty::ir::IrSamMethod::FunctionTypeInvoke
            )
        ) && frame.method != Some(target.method_target)
            && frame.parameters.len() == target.declared_parameters.len()
    })
}

/// Whether the JVM result of `target`'s method is the wrapper of its scalar Kotlin result.
pub(crate) fn boxes_sam_result(target: &krusty::ir::IrSamTarget) -> bool {
    sam_results_boxed_over(target).next().is_some()
}

/// The semantic scalar result of the selected dependency member when its exact class-file slot is
/// that scalar's wrapper. The identity is already frozen at the frontend/backend boundary; a
/// missing fact is an invalid backend input, never a reason to guess from the semantic type.
pub(crate) fn external_boxed_result(
    callables: &krusty::backend::CheckedBackendCallables,
    target: ExternalCallableId,
    declared: Ty,
) -> Result<Option<Ty>, SkipReason> {
    let callable = callables
        .callable_declaration(target)
        .ok_or(SkipReason::Bridges)?;
    if callable.kind != krusty::libraries::ExternalCallableKind::Member || !scalar_result(declared)
    {
        return Ok(None);
    }
    let wrapper = ir_ty_to_jvm(&Ty::nullable(declared));
    let physical = ir_ty_to_jvm(&callable.physical_ret);
    Ok((physical == wrapper).then_some(declared))
}

impl OverrideResults {
    /// Whether `function`'s JVM result is the wrapper of its scalar one.
    pub(crate) fn boxes(&self, function: FunId) -> bool {
        self.boxed.contains(&function)
    }

    /// The result `function` is declared with on the JVM: its Kotlin result, or that result's
    /// wrapper when it is boxed.
    pub(crate) fn physical_result(&self, ir: &IrFile, function: FunId) -> Ty {
        let result = ir.functions[function as usize].ret;
        if self.boxes(function) {
            Ty::nullable(result)
        } else {
            result
        }
    }

    /// Whether the getter of the `index`th property of `owner`, a class of this file, returns the
    /// wrapper of the property's scalar type.
    pub(crate) fn boxes_member_property(&self, owner: TypeName, index: u32) -> bool {
        self.boxed_members.contains(&(owner, index))
    }

    /// The scalar type of the current-module property `property`, in this file or another, when
    /// its getter returns that scalar's wrapper.
    pub(crate) fn boxed_property_result(&self, ir: &IrFile, property: PropertyId) -> Option<Ty> {
        if self.boxed_properties.contains(&property) {
            return ir
                .checked_properties
                .get(&property)
                .map(|declared| declared.ty);
        }
        if ir.checked_properties.contains_key(&property) {
            return None;
        }
        boxed_other_file_property_result(ir, property)
    }

    /// Record that the value-class pass realized `call` as a static call of the `-impl` of a member
    /// whose JVM result is the wrapper of the scalar `result`.
    pub(crate) fn record_static_member_call(&mut self, call: ExprId, result: Ty) {
        self.static_member_calls.insert(call, result);
    }

    /// The scalar Kotlin result of the current-module declaration `callable`, in this file or
    /// another, when its JVM result is that scalar's wrapper.
    pub(crate) fn boxed_callable_result(&self, ir: &IrFile, callable: CallableId) -> Option<Ty> {
        match ir.checked_callable_functions.get(&callable) {
            Some(&function) => self
                .boxes(function)
                .then(|| ir.functions[function as usize].ret),
            None => ir
                .referenced_module_callables
                .get(&callable)
                .filter(|declaration| {
                    !declaration
                        .flags
                        .has(krusty::fir::DeclarationFlags::SUSPEND)
                        && declaration.overridden_results.iter().any(|&overridden| {
                            scalar_over_reference(declaration.result, overridden)
                        })
                })
                .map(|declaration| declaration.result),
        }
    }

    /// The scalar Kotlin result of the call `expression`, when its callee returns the wrapper in
    /// its place: a member call through the class, a `super` call, a member call of a declaration
    /// in another file, or the static member a value-class call was realized as.
    pub(crate) fn boxed_call_result(&self, ir: &IrFile, expression: ExprId) -> Option<Ty> {
        if let Some(boxed) = self.declared_boxed_call_result(ir, expression) {
            // A call realized through an overridden dependency slot takes that slot's descriptor:
            // `Collection.size()I` for an `override val size: Int` returns the scalar itself.
            return match ir.jvm_overridden_call_realizations.get(&expression) {
                Some(realization)
                    if realization
                        .descriptor
                        .rsplit_once(')')
                        .is_some_and(|(_, result)| result.len() == 1) =>
                {
                    None
                }
                _ => Some(boxed),
            };
        }
        // An intersection fake-override call can select a primitive-returning member whose
        // realized JVM descriptor belongs to a reference-returning sibling, so callers must
        // unbox the reference result.
        let realization = ir.jvm_overridden_call_realizations.get(&expression)?;
        let result_is_reference = realization
            .descriptor
            .rsplit_once(')')
            .is_some_and(|(_, result)| result.starts_with('L') || result.starts_with('['));
        if !result_is_reference {
            return None;
        }
        let scalar = match ir.expr(expression) {
            IrExpr::MethodCall { class, index, .. } => {
                let function = ir.classes[*class as usize].methods[*index as usize];
                ir.functions[function as usize].ret
            }
            IrExpr::Call { callee, .. } => match &**callee {
                Callee::Virtual {
                    params: Some((_, ret)),
                    ..
                } => *ret,
                Callee::Virtual {
                    params: None,
                    descriptor,
                    ..
                } if descriptor
                    .rsplit_once(')')
                    .is_some_and(|(_, result)| result.len() == 1 && result != "V") =>
                {
                    ir.logical_type(expression)?
                }
                _ => return None,
            },
            _ => return None,
        };
        (scalar.is_jvm_scalar() && !scalar.is_unsigned()).then_some(scalar)
    }

    fn declared_boxed_call_result(&self, ir: &IrFile, expression: ExprId) -> Option<Ty> {
        match ir.expr(expression) {
            IrExpr::MethodCall { class, index, .. } => {
                let function = ir.classes[*class as usize].methods[*index as usize];
                self.boxes(function)
                    .then(|| ir.functions[function as usize].ret)
            }
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Special {
                source: Some(callable),
                ..
            }
            | Callee::Virtual {
                module_target: Some(callable),
                ..
            } = &**call_callee =>
            {
                self.boxed_callable_result(ir, *callable)
            }
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Virtual {
                target:
                    Some(krusty::ir::IrVirtualTarget::PropertyGetter(
                        krusty::fir::ResolvedPropertyOverrideTarget::Module(property),
                    )),
                ..
            } = &**call_callee =>
            {
                self.boxed_property_result(ir, *property)
            }
            // An interface-delegation forwarder of a class in another file; one in this file is
            // called as that class's own method.
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Virtual {
                target:
                    Some(
                        krusty::ir::IrVirtualTarget::DelegatedFunction { results, .. }
                        | krusty::ir::IrVirtualTarget::DelegatedPropertyGetter { results, .. },
                    ),
                ..
            } = &**call_callee =>
            {
                (!ir.suspend_calls.contains_key(&expression))
                    .then(|| boxed_forwarder_result(results))
                    .flatten()
            }
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Static { .. } = &**call_callee => {
                self.static_member_calls.get(&expression).copied()
            }
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Special { source: None, .. } = &**call_callee => {
                self.boxed_super_calls.get(&expression).copied()
            }
            _ => None,
        }
    }
}

/// The scalar result of an interface-delegation forwarder whose JVM result is its wrapper, because
/// a member it overrides returns a reference. A value class is no such scalar: its forwarder
/// returns the carrier.
pub(crate) fn boxed_forwarder_result(results: &krusty::ir::IrForwarderResults) -> Option<Ty> {
    results
        .overridden
        .iter()
        .any(|&overridden| scalar_over_reference(results.declared, overridden))
        .then_some(results.declared)
}

/// Source classes, enum-entry subclasses, and anonymous classes copied for a reified inline call.
/// A copied class is not a source declaration, but it carries the declaration's override edges
/// retargeted at its specialized methods, and those methods need the same bridges.
pub(super) fn realizes_overrides(ir: &IrFile, class: usize) -> bool {
    let declaration = &ir.classes[class];
    declaration.is_source_declared
        || declaration.is_enum_entry
        || ir
            .specialized_anonymous_classes
            .contains_key(&u32::try_from(class).expect("class index"))
}

/// Whether `class` realizes the members that `declaration` declares: it is that class, or an inline
/// expansion's copy of it, directly or through an earlier copy. A copy's property override edges
/// still name the declaration's checked property, whose declaring class is the source.
pub(super) fn realizes_members_of(ir: &IrFile, class: usize, declaration: u32) -> bool {
    let mut current = u32::try_from(class).expect("class index");
    loop {
        if current == declaration {
            return true;
        }
        let Some(specialization) = ir.specialized_anonymous_classes.get(&current) else {
            return false;
        };
        current = specialization.source;
    }
}

/// Choose the wrapper as the JVM result of every override whose scalar result stands over a
/// reference-returning overridden slot. Common IR is read, never changed.
pub(super) fn box_scalar_override_results(
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    property_realizations: &crate::property_realizations::PropertyRealizations,
) -> Result<OverrideResults, SkipReason> {
    let mut results = OverrideResults::default();
    for class in &ir.classes {
        if let Some(wrapper) = &class.sam_wrapper {
            if wrapper.boxes_primitive_result {
                results.boxed.insert(wrapper.method);
            }
        }
    }
    for (class, declaration) in ir.classes.iter().enumerate() {
        // The classes whose override edges the bridge pass reads; see `derive_bridges`.
        if !realizes_overrides(ir, class) {
            continue;
        }
        let owner = declaration.fq_name;
        let Some(edges) = ir.function_overrides.get(&owner) else {
            continue;
        };
        for edge in edges {
            let Some(function) = crate::bridges::implementation_function(ir, edge) else {
                continue;
            };
            let dependency_boxed_result = match edge.overridden {
                krusty::fir::ResolvedFunctionOverrideTarget::External(target) if !edge.suspend => {
                    external_boxed_result(callables, target, edge.declared_result)?.is_some()
                }
                _ => false,
            };
            // A big-arity function type is realized as `FunctionN`, whose single `invoke` takes
            // the arguments packed in an array: kotlinc's vararg-bridge lowering detaches the
            // override from the arity-specific `invoke`, so its scalar result keeps its unboxed
            // JVM carrier and only the packed bridge returns the box.
            let packed_function_invoke =
                krusty::libraries::function_classifiers::classifier(edge.overridden_owner)
                    .is_some_and(|function| {
                        !function.is_reflective()
                            && krusty::jvm::names::uses_function_n(function.arity())
                    });
            let result = ir.functions[function as usize].ret;
            if edge.implementation_owner == owner
                && ir.classes[class].methods.contains(&function)
                && scalar_result(result)
                && !ir.suspend_funs.contains(&function)
                && !packed_function_invoke
                && (scalar_over_reference(result, edge.declared_result) || dependency_boxed_result)
            {
                results.boxed.insert(function);
            }
        }
        box_scalar_property_overrides(ir, callables, owner, &mut results)?;
    }
    for (call, property) in property_realizations.super_getters() {
        if let Some(result) = results.boxed_property_result(ir, property) {
            results.boxed_super_calls.insert(call, result);
        }
    }
    results
        .boxed_super_calls
        .extend(property_realizations.boxed_super_calls());
    Ok(results)
}

fn boxed_other_file_property_result(ir: &IrFile, property: PropertyId) -> Option<Ty> {
    ir.referenced_module_properties
        .get(&property)
        .filter(|declaration| {
            declaration
                .overridden_types
                .iter()
                .any(|&overridden| scalar_over_reference(declaration.ty, overridden))
        })
        .map(|declaration| declaration.ty)
}

fn property_override_boxes_scalar(
    callables: &krusty::backend::CheckedBackendCallables,
    owner: TypeName,
    edge: &krusty::ir::IrPropertyOverride,
) -> Result<bool, SkipReason> {
    Ok(edge.implementation_owner == owner
        && scalar_result(edge.implementation_type)
        && (scalar_over_reference(edge.implementation_type, edge.declared_type)
            || external_boxed_getter(callables, edge.overridden, edge.declared_type)?))
}

/// The scalar Kotlin type of `property`, in this file or another, when the JVM realizes its
/// getter as that scalar's wrapper over a reference-returning overridden slot.
pub(crate) fn boxed_property_override_result(
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    property: PropertyId,
) -> Result<Option<Ty>, SkipReason> {
    let Some(declared) = ir.checked_properties.get(&property) else {
        return Ok(boxed_other_file_property_result(ir, property));
    };
    let Some(krusty::ir::IrLocalPropertyLayout::Member { owner, .. }) =
        ir.local_property_layouts.get(&property)
    else {
        return Ok(None);
    };
    if !ir
        .classes
        .iter()
        .enumerate()
        .any(|(class, declaration)| declaration.fq_name == *owner && realizes_overrides(ir, class))
    {
        return Ok(None);
    }
    for edge in ir.property_overrides.get(owner).into_iter().flatten() {
        if edge.implementation_getter.is_none()
            && edge.implementation.checked()
                == Some(krusty::fir::ResolvedPropertyOverrideTarget::Module(
                    property,
                ))
            && property_override_boxes_scalar(callables, *owner, edge)?
        {
            return Ok(Some(declared.ty));
        }
    }
    Ok(None)
}

/// The property analogue: a scalar property of `owner` overriding one whose JVM representation is
/// a reference, or a dependency getter already returning the wrapper, returns the wrapper from its
/// getter, its source-written getter or the delegation forwarder standing for it included.
fn box_scalar_property_overrides(
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    owner: TypeName,
    results: &mut OverrideResults,
) -> Result<(), SkipReason> {
    let Some(edges) = ir.property_overrides.get(&owner) else {
        return Ok(());
    };
    for edge in edges {
        if !property_override_boxes_scalar(callables, owner, edge)? {
            continue;
        }
        if let Some(forwarder) = edge.implementation_getter {
            results.boxed.insert(forwarder);
            continue;
        }
        let Some(krusty::fir::ResolvedPropertyOverrideTarget::Module(property)) =
            edge.implementation.checked()
        else {
            continue;
        };
        let layout = ir.local_property_layouts.get(&property);
        // A member extension property's accessors are plain functions of the class, so only its
        // getter function is realized as the wrapper.
        if let Some(krusty::ir::IrLocalPropertyLayout::MemberExtension {
            owner: declaring,
            getter,
            ..
        }) = layout
        {
            if *declaring == owner {
                results.boxed_properties.insert(property);
                results.boxed.insert(*getter);
            }
            continue;
        }
        let Some(krusty::ir::IrLocalPropertyLayout::Member {
            owner: declaring,
            getter,
            property: index,
            ..
        }) = layout
        else {
            continue;
        };
        if *declaring != owner {
            continue;
        }
        results.boxed_properties.insert(property);
        results.boxed_members.insert((owner, *index));
        if let Some(getter) = getter {
            results.boxed.insert(*getter);
        }
    }
    Ok(())
}

/// Whether `property`, when a dependency's, has a getter returning the wrapper of its scalar
/// `declared` type (see [`external_boxed_result`]).
pub(crate) fn external_boxed_getter(
    callables: &krusty::backend::CheckedBackendCallables,
    property: krusty::fir::ResolvedPropertyOverrideTarget,
    declared: Ty,
) -> Result<bool, SkipReason> {
    match property {
        krusty::fir::ResolvedPropertyOverrideTarget::External(target) => {
            Ok(external_boxed_result(callables, target, declared)?.is_some())
        }
        krusty::fir::ResolvedPropertyOverrideTarget::Module(_) => Ok(false),
    }
}

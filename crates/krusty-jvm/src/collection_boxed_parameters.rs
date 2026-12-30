//! Boxed `int`-carried parameter representation for overrides of `MutableCollection.remove`.
//!
//! `kotlin.collections.MutableCollection.remove(element: E): Boolean` shares the Java name
//! `remove` with `java.util.List.remove(int): E`. To avoid a JVM descriptor collision whenever `E`
//! has JVM carrier `int` (`Int`, `UInt`, or a value class whose recursive underlying carrier is
//! `int`), kotlinc boxes parameter 0 (`Ljava/lang/Integer;`, `Lkotlin/UInt;`, `LZ;`), marks it
//! `@Nullable` with no null-check assertion at method entry, and forwards the box straight into
//! `MutableCollection.remove`'s special bridge and reference slots while unboxing scalar uses.

use crate::forwarder_calls::realized_declarations;
use crate::read_only_collection_stubs::overridden_declaration_policy;
use krusty::backend::BackendModuleFacts;
use krusty::fir::{CallableId, ResolvedDelegatedMemberId, ResolvedFunctionOverrideTarget};
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{Callee, FunId, IrExpr, IrFile, IrFunctionOverride, IrVirtualTarget};
use krusty::jvm::classpath::Classpath;
use krusty::jvm::mapped_builtin_declarations::{
    boxes_int_carried_collection_parameter, MappedBuiltinMemberKind,
};
use krusty::jvm::method_descriptors::{jvm_declared_ty, jvm_tys};
use krusty::jvm::names::method_descriptor;
use krusty::types::{Ty, TypeName};

/// Whether non-null `ty` has JVM carrier `I` (`Int`, `UInt`, or a non-null value class whose
/// recursive underlying carrier is `I`). Nullable types carry `null` via references already.
pub(crate) fn is_int_carried_parameter(ir: &IrFile, mut ty: Ty) -> bool {
    let mut visited = HashSet::default();
    loop {
        if ty.is_nullable() {
            return false;
        }
        let canonical = ty.canonical_semantic();
        if matches!(canonical, Ty::Int | Ty::UInt) {
            return true;
        }
        let Some(classifier) = canonical.obj_internal() else {
            return false;
        };
        if !visited.insert(classifier) {
            return false;
        }
        let Some(underlying) = ir.value_class_underlying_name(classifier) else {
            return false;
        };
        ty = underlying;
    }
}

/// The leaf physical JVM scalar carrier (`Ty::Int`) of a semantic `int`-carried type (`Int`, `UInt`,
/// or a value class wrapping one).
pub(crate) fn unboxed_jvm_carrier(ir: &IrFile, mut ty: Ty) -> Ty {
    let mut visited = HashSet::default();
    loop {
        let canonical = ty.canonical_semantic();
        if matches!(canonical, Ty::Int | Ty::UInt) {
            return krusty::jvm::physical_type::ir_ty_to_jvm(&canonical);
        }
        let Some(classifier) = canonical
            .obj_internal()
            .filter(|classifier| visited.insert(*classifier))
        else {
            return Ty::Int;
        };
        let Some(underlying) = ir.value_class_underlying_name(classifier) else {
            return Ty::Int;
        };
        ty = underlying;
    }
}

/// Whether overriding `(owner, name, declared_parameters, declared_result)` inherits kotlinc's
/// boxed `int`-carrier parameter rule (`MutableCollection.remove(Object)Z`).
pub(crate) fn overrides_int_boxed_collection_declaration(
    classpath: &Classpath,
    owner: TypeName,
    name: &str,
    declared_parameters: &[Ty],
    declared_result: Ty,
) -> bool {
    let declared = jvm_tys(declared_parameters);
    let descriptor = method_descriptor(&declared, jvm_declared_ty(&declared_result));
    overridden_declaration_policy(classpath, owner, |candidate| {
        boxes_int_carried_collection_parameter(
            candidate,
            name,
            &descriptor,
            MappedBuiltinMemberKind::Function,
        )
        .then_some(())
    })
    .is_some()
}

/// Box the parameter of an interface-delegation forwarder that inherits kotlinc's rule from one of
/// the declarations it `realizes`.
pub(crate) fn box_int_carried_forwarder_parameter(
    ir: &IrFile,
    classpath: &Classpath,
    parameters: &mut [Ty],
    realizes: impl FnOnce() -> Vec<IrFunctionOverride>,
) {
    let [parameter] = parameters else {
        return;
    };
    if is_int_carried_parameter(ir, *parameter)
        && realizes().iter().any(|declaration| {
            overrides_int_boxed_collection_declaration(
                classpath,
                declaration.overridden_owner,
                &declaration.name,
                &declaration.declared_parameters,
                declaration.declared_result,
            )
        })
    {
        *parameter = Ty::nullable(*parameter);
    }
}

/// Functions and module callables of this file whose parameter 0 is boxed instead of unboxed `int`.
#[derive(Default)]
pub(crate) struct CollectionBoxedParameters {
    by_function: HashMap<FunId, Ty>,
    disabled_interface_holders: HashSet<FunId>,
    module_callables: HashMap<CallableId, Ty>,
    /// Forwarders of other files' delegating classes that a call of this file enters.
    forwarders: HashMap<ResolvedDelegatedMemberId, Ty>,
}

pub(super) fn select(
    ir: &IrFile,
    classpath: &Classpath,
    module: &BackendModuleFacts,
    jvm_default: crate::ir_emit::JvmDefaultMode,
) -> CollectionBoxedParameters {
    let mut selected = CollectionBoxedParameters::select(ir, classpath, jvm_default);
    selected.forwarders = called_forwarders(ir, classpath, module);
    selected
}

/// The `int`-carried parameter that the forwarder each call of another file's class enters takes
/// as a box.
fn called_forwarders(
    ir: &IrFile,
    classpath: &Classpath,
    module: &BackendModuleFacts,
) -> HashMap<ResolvedDelegatedMemberId, Ty> {
    ir.exprs
        .iter()
        .filter_map(|expression| {
            let IrExpr::Call { callee, .. } = expression else {
                return None;
            };
            let Callee::Virtual {
                owner,
                params: Some((parameters, _)),
                target: Some(IrVirtualTarget::DelegatedFunction { member, .. }),
                ..
            } = &**callee
            else {
                return None;
            };
            let mut physical = parameters.clone();
            box_int_carried_forwarder_parameter(ir, classpath, &mut physical, || {
                realized_declarations(ir, module, *owner, *member, None)
            });
            (physical != *parameters).then(|| (*member, parameters[0]))
        })
        .collect()
}

impl CollectionBoxedParameters {
    /// Collect every function of this file and referenced module callable whose parameter 0
    /// overrides `MutableCollection.remove` with an `int`-carried non-null semantic type.
    pub(super) fn select(
        ir: &IrFile,
        classpath: &Classpath,
        jvm_default: crate::ir_emit::JvmDefaultMode,
    ) -> Self {
        let mut result = Self::default();
        for (class_index, class) in ir.classes.iter().enumerate() {
            if !crate::override_results::realizes_overrides(ir, class_index) {
                continue;
            }
            let disabled_interface = class.is_interface
                && crate::declared_jvm_default::of_class(class, jvm_default)
                    == crate::ir_emit::JvmDefaultMode::Disable;
            let owner = class.fq_name;
            let Some(edges) = ir.function_overrides.get(&owner) else {
                continue;
            };
            for edge in edges {
                if edge.implementation_owner != owner || edge.suspend {
                    continue;
                }
                let Some(function) = crate::bridges::implementation_function(ir, edge) else {
                    continue;
                };
                if !class.methods.contains(&function) || result.by_function.contains_key(&function)
                {
                    continue;
                }
                let params = &ir.functions[function as usize].params;
                if params.len() != 1 {
                    continue;
                }
                let param0 = params[0];
                if is_int_carried_parameter(ir, param0)
                    && overrides_int_boxed_collection_declaration(
                        classpath,
                        edge.overridden_owner,
                        &edge.name,
                        &edge.declared_parameters,
                        edge.declared_result,
                    )
                {
                    result.by_function.insert(function, param0);
                    if disabled_interface && ir.functions[function as usize].body.is_some() {
                        result.disabled_interface_holders.insert(function);
                    }
                }
            }
        }
        for (&callable, declaration) in &ir.referenced_module_callables {
            if let Some(&function) = ir.checked_callable_functions.get(&callable) {
                if let Some(&param0) = result.by_function.get(&function) {
                    result.module_callables.insert(callable, param0);
                }
                continue;
            }
            if declaration.is_suspend() || declaration.parameters.len() != 1 {
                continue;
            }
            let param0 = declaration.parameters[0];
            if is_int_carried_parameter(ir, param0)
                && declaration
                    .overridden_declarations
                    .iter()
                    .any(|overridden| {
                        overrides_int_boxed_collection_declaration(
                            classpath,
                            overridden.owner,
                            &overridden.name,
                            &overridden.parameters,
                            overridden.result,
                        )
                    })
            {
                result.module_callables.insert(callable, param0);
            }
        }
        for (&callable, &function) in &ir.checked_callable_functions {
            if let Some(&param0) = result.by_function.get(&function) {
                result.module_callables.insert(callable, param0);
            }
        }
        result
    }

    pub(crate) fn is_disabled_interface_holder(&self, function: FunId) -> bool {
        self.disabled_interface_holders.contains(&function)
    }

    pub(crate) fn boxed_override_semantic_parameter(
        &self,
        ir: &IrFile,
        callables: &krusty::backend::CheckedBackendCallables,
        target: Option<ResolvedFunctionOverrideTarget>,
        semantic_params: &[Ty],
    ) -> Option<Ty> {
        let target = target?;
        match target {
            ResolvedFunctionOverrideTarget::Module(callable) => {
                self.module_callable_semantic_parameter(ir, callable)
            }
            ResolvedFunctionOverrideTarget::External(_) => {
                Self::external_callable_boxes_int_param(ir, callables, target, semantic_params)
                    .then(|| semantic_params[0])
            }
        }
    }

    pub(crate) fn boxes(&self, function: FunId) -> bool {
        self.by_function.contains_key(&function)
    }

    pub(crate) fn semantic_parameter(&self, function: FunId) -> Option<Ty> {
        self.by_function.get(&function).copied()
    }

    /// Physical parameter index in `ir.functions[function].params` (`1` when preceded by a value
    /// class's moved carrier receiver, else `0`).
    pub(crate) fn physical_parameter_index(&self, ir: &IrFile, function: FunId) -> Option<usize> {
        self.by_function
            .contains_key(&function)
            .then(|| usize::from(ir.jvm_value_class_receiver_impls.contains(&function)))
    }

    /// For `Int`/`UInt`, returns `(value_slot_index, scalar_ty)` so the body unboxes scalar uses
    /// while forwarding the boxed reference unchanged to reference slots.
    pub(crate) fn boxed_scalar_parameter(
        &self,
        ir: &IrFile,
        function: FunId,
        receiver_value: bool,
    ) -> Option<(u32, Ty)> {
        let semantic = self.semantic_parameter(function)?;
        let canonical = semantic.canonical_semantic();
        if !matches!(canonical, Ty::Int | Ty::UInt) {
            return None;
        }
        let index = self.physical_parameter_index(ir, function)?;
        Some((index as u32 + u32::from(receiver_value), canonical))
    }

    /// The semantic `int`-carried parameter 0 of a current-module callable (same file or another
    /// file in this module) whose JVM descriptor boxes it.
    pub(crate) fn module_callable_semantic_parameter(
        &self,
        ir: &IrFile,
        callable: CallableId,
    ) -> Option<Ty> {
        if let Some(&function) = ir.checked_callable_functions.get(&callable) {
            return self.semantic_parameter(function);
        }
        self.module_callables.get(&callable).copied()
    }

    pub(crate) fn virtual_target_semantic_parameter(&self, target: IrVirtualTarget) -> Option<Ty> {
        match target {
            IrVirtualTarget::Function(ResolvedFunctionOverrideTarget::Module(callable)) => {
                self.module_callables.get(&callable).copied()
            }
            IrVirtualTarget::DelegatedFunction { member, .. } => {
                self.forwarders.get(&member).copied()
            }
            _ => None,
        }
    }

    /// Box parameter 0 in physical signatures, strip its non-null entry check, keep user
    /// value-class body slots boxed (so member accesses unbox them), and rewrite `super` calls.
    pub(crate) fn realize_after_mangling(
        &self,
        ir: &mut IrFile,
        under: &krusty::value_classes::UnderlyingTypes,
        orig_params: &mut [Vec<Ty>],
        source_function_params: &mut [Vec<Ty>],
        slot_types: &mut [HashMap<u32, Ty>],
    ) {
        if self.by_function.is_empty() && self.module_callables.is_empty() {
            return;
        }
        let mut boxed_vc_fids = HashSet::default();
        for (&fid, &semantic_param0) in &self.by_function {
            let param_idx = usize::from(ir.jvm_value_class_receiver_impls.contains(&fid));
            let boxed = Ty::nullable(semantic_param0);
            if let Some(slot) = ir.functions[fid as usize].params.get_mut(param_idx) {
                *slot = boxed;
            }
            if let Some(params) = source_function_params.get_mut(fid as usize) {
                if let Some(param0) = params.get_mut(0) {
                    *param0 = boxed;
                }
            }
            if let Some(check) = ir.functions[fid as usize].param_checks.get_mut(param_idx) {
                *check = None;
            }
            if !self.is_disabled_interface_holder(fid)
                && semantic_param0
                    .obj_internal()
                    .is_some_and(|fq| under.contains_key(&fq))
            {
                slot_types[fid as usize].insert(1, boxed);
                orig_params[fid as usize][0] = boxed;
                boxed_vc_fids.insert(fid);
            }
        }
        if !boxed_vc_fids.is_empty() {
            crate::value_classes::call_arguments::record_method_parameters(
                ir,
                &boxed_vc_fids,
                orig_params,
            );
        }
        for expression in &mut ir.exprs {
            let IrExpr::Call { callee, .. } = expression else {
                continue;
            };
            let Callee::Special {
                source: Some(callable),
                descriptor,
                ..
            } = &mut **callee
            else {
                continue;
            };
            let Some(&semantic) = self.module_callables.get(callable) else {
                continue;
            };
            let boxed = jvm_declared_ty(&Ty::nullable(semantic));
            *descriptor = method_descriptor(&[boxed], Ty::Boolean);
        }
    }

    /// Whether a selected external override (`edge.implementation` or `edge.overridden`) declares a
    /// boxed reference parameter 0 for an `int`-carried semantic parameter.
    pub(crate) fn external_callable_boxes_int_param(
        ir: &IrFile,
        callables: &krusty::backend::CheckedBackendCallables,
        target: ResolvedFunctionOverrideTarget,
        params: &[Ty],
    ) -> bool {
        let ResolvedFunctionOverrideTarget::External(external) = target else {
            return false;
        };
        if params.len() != 1 || !is_int_carried_parameter(ir, params[0]) {
            return false;
        }
        callables.callable(external).is_some_and(|fact| {
            fact.physical_params.len() == 1 && fact.physical_params[0].is_reference()
        })
    }

    /// Whether `edge`'s `concrete_params[0]` must stay boxed for an external Kotlin superclass
    /// override (`inherited` from a dependency compiled by kotlinc).
    pub(crate) fn external_implementation_boxes(
        ir: &IrFile,
        callables: &krusty::backend::CheckedBackendCallables,
        edge: &IrFunctionOverride,
        concrete_params: &[Ty],
        classpath: &Classpath,
    ) -> bool {
        Self::external_callable_boxes_int_param(ir, callables, edge.implementation, concrete_params)
            && overrides_int_boxed_collection_declaration(
                classpath,
                edge.overridden_owner,
                &edge.name,
                &edge.declared_parameters,
                edge.declared_result,
            )
    }
}

#[cfg(test)]
mod tests {
    use super::is_int_carried_parameter;
    use krusty::ir::IrFile;
    use krusty::types::{type_name, Ty};

    fn value_class(ir: &mut IrFile, name: &str, underlying: Ty) -> Ty {
        let fq_name = type_name(name);
        ir.insert_external_value_class_name(fq_name, underlying);
        Ty::obj_name(fq_name)
    }

    #[test]
    fn recognizes_int_carriers_recursively_and_rejects_nullables_and_other_primitives() {
        let mut ir = IrFile::default();
        let z = value_class(&mut ir, "test/Z", Ty::Int);
        let zuint = value_class(&mut ir, "test/ZUInt", Ty::UInt);
        let z2 = value_class(&mut ir, "test/Z2", z);
        let zn = value_class(&mut ir, "test/ZN", Ty::nullable(Ty::Int));
        let zshort = value_class(&mut ir, "test/ZShort", Ty::Short);
        let zlong = value_class(&mut ir, "test/ZLong", Ty::Long);

        assert!(is_int_carried_parameter(&ir, Ty::Int));
        assert!(is_int_carried_parameter(&ir, Ty::UInt));
        assert!(is_int_carried_parameter(&ir, z));
        assert!(is_int_carried_parameter(&ir, zuint));
        assert!(is_int_carried_parameter(&ir, z2));

        assert!(!is_int_carried_parameter(&ir, Ty::nullable(Ty::Int)));
        assert!(!is_int_carried_parameter(&ir, Ty::nullable(Ty::UInt)));
        assert!(!is_int_carried_parameter(&ir, Ty::nullable(z)));
        assert!(!is_int_carried_parameter(&ir, zn));
        assert!(!is_int_carried_parameter(&ir, Ty::Long));
        assert!(!is_int_carried_parameter(&ir, Ty::Short));
        assert!(!is_int_carried_parameter(&ir, Ty::Byte));
        assert!(!is_int_carried_parameter(&ir, Ty::Char));
        assert!(!is_int_carried_parameter(&ir, Ty::Boolean));
        assert!(!is_int_carried_parameter(&ir, zshort));
        assert!(!is_int_carried_parameter(&ir, zlong));
        assert!(!is_int_carried_parameter(&ir, Ty::String));
    }
}

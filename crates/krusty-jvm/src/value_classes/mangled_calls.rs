//! Calls whose selected source declaration has a value-class-mangled JVM realization.

use krusty::fx_hash::{HashMap, HashSet};

use super::{erase_descriptor, ir_method_desc, Under};
use krusty::ir::{Callee, ExprId, IrExpr, IrFile, IrLocalPropertyLayout};
use krusty::types::Ty;

/// The recorded JVM facts of one renamed declaration: its source name, and its exact descriptor
/// plus checked parameter types when the function is not itself value-lowered or suspend.
type RenamedDeclaration = (String, Option<(String, Vec<Ty>)>);

pub(super) fn rename(
    ir: &mut IrFile,
    renamed_functions: &HashSet<u32>,
    checked_parameters: &[Vec<Ty>],
    lowered_value_members: &HashSet<u32>,
    suspend_functions: &HashSet<u32>,
    under: &Under,
) {
    // A physical owner can be the receiver's subclass rather than the selected declaration's
    // owner. Never reinterpret that owner plus the source spelling as a declaration: an inherited
    // external generic method can otherwise collide with a same-named source override whose value-
    // class result has a different JVM representation. Resolve only the exact checked module
    // identity that common IR already records on the call.
    let declarations: HashMap<krusty::fir::CallableId, RenamedDeclaration> = ir
        .checked_callable_functions
        .iter()
        .filter(|(_, function)| renamed_functions.contains(*function))
        .map(|(&callable, &function)| {
            let declaration = &ir.functions[function as usize];
            let exact_descriptor = (!lowered_value_members.contains(&function)
                && !suspend_functions.contains(&function))
            .then(|| {
                (
                    ir_method_desc(&declaration.params, &declaration.ret),
                    checked_parameters[function as usize].clone(),
                )
            });
            (callable, (declaration.name.clone(), exact_descriptor))
        })
        .collect();
    // A call to a renamed declaration of this file passes that exact declaration's checked
    // parameters: a value class there is taken unboxed, and a reference supertype of one boxes it,
    // even where that supertype is also the value class's own underlying type.
    let mut declared_parameters = Vec::new();
    for (index, e) in ir.exprs.iter_mut().enumerate() {
        if let IrExpr::Call { callee, .. } = e {
            let selected = match &**callee {
                Callee::Special {
                    source: Some(source),
                    ..
                } => Some(*source),
                Callee::Virtual {
                    target:
                        Some(krusty::ir::IrVirtualTarget::Function(
                            krusty::fir::ResolvedFunctionOverrideTarget::Module(source),
                        )),
                    ..
                } => Some(*source),
                _ => None,
            };
            if let Some((mangled, declaration)) =
                selected.and_then(|selected| declarations.get(&selected))
            {
                match &mut **callee {
                    Callee::Special {
                        name,
                        descriptor: call_descriptor,
                        ..
                    }
                    | Callee::Virtual {
                        name,
                        descriptor: call_descriptor,
                        ..
                    } => {
                        *name = mangled.clone();
                        if let Some((descriptor, parameters)) = declaration {
                            *call_descriptor = descriptor.clone();
                            declared_parameters.push((index as ExprId, parameters.clone()));
                        } else {
                            *call_descriptor = erase_descriptor(call_descriptor, under);
                        }
                    }
                    _ => unreachable!("selected mangled calls are virtual or special"),
                }
            }
        }
    }
    for (call, parameters) in declared_parameters {
        ir.call_declared_params
            .insert(call, parameters.into_boxed_slice());
    }
}

/// Property accessor functions realized in source layouts or generated as interface-delegation
/// property forwarders; `kotlinc` names their extension receiver `$this$<property>` rather than
/// after the accessor's value-class-mangled name.
pub(super) fn property_accessors(ir: &IrFile) -> HashSet<u32> {
    ir.local_property_layouts
        .values()
        .flat_map(IrLocalPropertyLayout::accessor_functions)
        .chain(
            ir.property_overrides
                .values()
                .flatten()
                .flat_map(|edge| [edge.implementation_getter, edge.implementation_setter])
                .flatten(),
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::fir::{CallableId, ExternalCallableId, ResolvedFunctionOverrideTarget};
    use krusty::ir::{IrFunction, IrVirtualTarget};
    use krusty::types::{type_name, Ty};

    #[test]
    fn a_retargeted_external_call_does_not_adopt_a_source_override_abi() {
        let owner = type_name("review/ConcreteReceiver");
        let source = CallableId::from_raw(7);
        let external = ExternalCallableId::from_raw(11);
        let mut ir = IrFile::default();
        let function = ir.add_fun(IrFunction {
            name: "selected-mangled".to_string(),
            params: Vec::new(),
            ret: Ty::String,
            body: None,
            is_static: false,
            dispatch_receiver: Some(owner),
            param_checks: Vec::new(),
        });
        ir.checked_callable_functions.insert(source, function);

        let source_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner,
                name: "selected".to_string(),
                descriptor: "()Ljava/lang/Object;".to_string(),
                params: None,
                interface: false,
                module_target: Some(source),
                target: Some(IrVirtualTarget::Function(
                    ResolvedFunctionOverrideTarget::Module(source),
                )),
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        let external_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                // Physical dispatch was retargeted to the source receiver class, but the selected
                // declaration remains the dependency callable and owns this descriptor.
                owner,
                name: "selected".to_string(),
                descriptor: "()Ljava/lang/Object;".to_string(),
                params: None,
                interface: false,
                module_target: None,
                target: Some(IrVirtualTarget::Function(
                    ResolvedFunctionOverrideTarget::External(external),
                )),
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });

        let checked_parameters = vec![Vec::new(); ir.functions.len()];
        rename(
            &mut ir,
            &[function].into_iter().collect(),
            &checked_parameters,
            &HashSet::default(),
            &HashSet::default(),
            &HashMap::default(),
        );

        let call = |expression| match ir.expr(expression) {
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Virtual {
                name, descriptor, ..
            } = &**call_callee =>
            {
                (name.as_str(), descriptor.as_str())
            }
            other => panic!("expected a virtual call, got {other:?}"),
        };
        assert_eq!(
            call(source_call),
            ("selected-mangled", "()Ljava/lang/String;")
        );
        assert_eq!(call(external_call), ("selected", "()Ljava/lang/Object;"));
        assert_eq!(
            ir.call_declared_params.get(&source_call).map(Box::as_ref),
            Some([].as_slice())
        );
        assert!(!ir.call_declared_params.contains_key(&external_call));
    }

    #[test]
    fn property_accessors_include_delegated_property_forwarders() {
        use krusty::fir::{PropertyId, ResolvedPropertyOverrideTarget};
        use krusty::ir::IrPropertyOverride;
        use krusty::types::type_name;

        let mut ir = IrFile::default();
        let iface = type_name("test/PropOps");
        let deleg = type_name("test/DelegPropOps");
        let layout_prop = PropertyId::from_raw(1);
        let deleg_prop = PropertyId::from_raw(2);

        ir.local_property_layouts.insert(
            layout_prop,
            IrLocalPropertyLayout::MemberExtension {
                owner: iface,
                interface: true,
                name: "extVal".to_string(),
                getter: 10,
                setter: Some(11),
                receiver: Ty::String,
                ty: Ty::String,
                context_parameters: Vec::new(),
                dispatched: true,
            },
        );
        let prop_target = ResolvedPropertyOverrideTarget::Module(deleg_prop);
        ir.property_overrides.insert(
            deleg,
            vec![IrPropertyOverride {
                implementation: prop_target,
                implementation_getter: Some(20),
                implementation_setter: Some(21),
                implementation_owner: deleg,
                overridden: prop_target,
                overridden_owner: iface,
                overridden_is_interface: true,
                name: "extVal".to_string(),
                declared_type: Ty::String,
                applied_type: Ty::String,
                implementation_type: Ty::String,
                declared_receiver: Some(Ty::String),
                implementation_receiver: Some(Ty::String),
                declared_contexts: Vec::new(),
                implementation_contexts: Vec::new(),
                declared_context_identities: Vec::new(),
                overridden_setter_value: None,
                implementation_mutable: true,
                has_kotlin_superclass_override: false,
                depth: 0,
            }],
        );

        let accessors = property_accessors(&ir);
        assert_eq!(accessors, [10, 11, 20, 21].into_iter().collect());
    }
}

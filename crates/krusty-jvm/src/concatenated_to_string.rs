//! kotlinc's `FlattenStringConcatenationLowering` for a `toString()` operand: a concatenation
//! appends the receiver of a `toString()` call (`Any.toString` or any override of it, never a
//! `super` call) itself, since appending a value already converts it to its string.
//!
//! On the JVM, kotlinc runs this after `JvmInlineClassLowering`, so a value-class `toString()`
//! has already become a static `toString-impl` call and keeps its call. This pass runs after the
//! value-class pass for the same reason; a static call has no dispatch receiver and is left alone.
//!
//! One `toString()` call stays: the receiver of a `+` whose result is a platform `String!`, a Java
//! method's. kotlinc wraps such a receiver in an implicit not-null cast, which its flattening does
//! not look through. An appended value is `Any?` and takes no cast.

use krusty::backend::class_tables::{any_member_of_declaration, AnyMember};
use krusty::backend::CheckedBackendCallables;
use krusty::fir::{CallableId, ResolvedFunctionOverrideTarget};
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{
    Callee, ExprId, FunId, IrConcatForm, IrConcatStep, IrExpr, IrFile, IrVirtualTarget,
};
use krusty::types::{wk, Ty, TypeName};

pub(crate) fn flatten_to_string_operands(ir: &mut IrFile, callables: &CheckedBackendCallables) {
    let calls = AnyToStringCalls::new(ir);
    let mut rewrites = Vec::new();
    for (index, expression) in ir.exprs.iter().enumerate() {
        let IrExpr::StringConcat(parts, form) = expression else {
            continue;
        };
        let plus_receivers = plus_receiver_parts(form);
        // The call `part` contributes its receiver in place of, unless it is kept.
        let replaced = |part: ExprId| {
            let kept = plus_receivers.iter().any(|&index| parts[index] == part)
                && calls.returns_platform_type(ir, callables, part);
            calls
                .to_string_receiver(ir, callables, part)
                .filter(|_| !kept)
        };
        if !parts.iter().any(|&part| replaced(part).is_some()) {
            continue;
        }
        let mut pending = parts.iter().rev().copied().collect::<Vec<_>>();
        let mut flattened = Vec::with_capacity(pending.len());
        while let Some(part) = pending.pop() {
            match replaced(part) {
                Some(receiver) => match ir.expr(receiver) {
                    // A concatenation receiver contributes its own parts, as kotlinc collects them.
                    IrExpr::StringConcat(inner, ..) => pending.extend(inner.iter().rev().copied()),
                    _ => pending.push(receiver),
                },
                None => flattened.push(part),
            }
        }
        rewrites.push((index, flattened));
    }
    for (index, parts) in rewrites {
        ir.exprs[index] = IrExpr::StringConcat(parts, krusty::ir::IrConcatForm::Template);
    }
}

/// The indices of the parts that are the receiver of a `+` as the source wrote it.
fn plus_receiver_parts(form: &IrConcatForm) -> Vec<usize> {
    let IrConcatForm::Source(steps) = form else {
        return Vec::new();
    };
    // Each value the steps so far produce: the part it is, when it is one.
    let mut values = Vec::new();
    let mut receivers = Vec::new();
    for step in steps {
        match step {
            IrConcatStep::Part(index) => values.push(Some(*index as usize)),
            IrConcatStep::Constant(_) => values.push(None),
            IrConcatStep::Template(count) => {
                values.truncate(values.len().saturating_sub(*count as usize));
                values.push(None);
            }
            IrConcatStep::Plus { .. } => {
                values.pop();
                receivers.extend(values.pop().flatten());
                values.push(None);
            }
            IrConcatStep::NullableToString { .. } => {
                values.pop();
                values.push(None);
            }
        }
    }
    receivers
}

/// Exact signature recognizer for virtual `kotlin/Any.toString(): String` and its overrides.
pub(crate) struct AnyToStringCalls {
    callables: HashMap<FunId, CallableId>,
    module_overrides: HashMap<CallableId, Vec<OverrideStep>>,
    function_overrides: HashMap<FunId, Vec<OverrideStep>>,
}

#[derive(Clone, Copy)]
struct OverrideStep {
    target: ResolvedFunctionOverrideTarget,
    is_any_to_string: bool,
}

impl AnyToStringCalls {
    pub(crate) fn new(ir: &IrFile) -> Self {
        let mut module_overrides: HashMap<CallableId, Vec<OverrideStep>> = HashMap::default();
        let mut function_overrides: HashMap<FunId, Vec<OverrideStep>> = HashMap::default();
        for edge in ir.function_overrides.values().flatten() {
            let step = OverrideStep {
                target: edge.overridden,
                is_any_to_string: is_any_to_string(
                    edge.overridden_owner,
                    &edge.name,
                    &edge.declared_parameters,
                    edge.declared_result,
                ),
            };
            if let ResolvedFunctionOverrideTarget::Module(callable) = edge.implementation {
                module_overrides.entry(callable).or_default().push(step);
            }
            if let Some(fun) = edge.implementation_function {
                function_overrides
                    .entry(fun)
                    .or_default()
                    .push(OverrideStep {
                        target: edge.overridden,
                        is_any_to_string: step.is_any_to_string,
                    });
            }
        }
        Self {
            callables: ir
                .checked_callable_functions
                .iter()
                .map(|(&callable, &function)| (function, callable))
                .collect(),
            module_overrides,
            function_overrides,
        }
    }

    /// The receiver of a virtual, argument-free `kotlin/Any.toString(): String` call (or override).
    pub(crate) fn to_string_receiver(
        &self,
        ir: &IrFile,
        callables: &CheckedBackendCallables,
        expression: ExprId,
    ) -> Option<ExprId> {
        match ir.expr(expression) {
            IrExpr::Call {
                callee: call_callee,
                dispatch_receiver: Some(receiver),
                args,
            } if let Callee::Virtual {
                module_target,
                target,
                ..
            } = &**call_callee
                && args.is_empty() =>
            {
                let resolved_target = target
                    .as_ref()
                    .and_then(|target| match target {
                        IrVirtualTarget::Function(function)
                        | IrVirtualTarget::DelegatedFunction {
                            overridden: function,
                            ..
                        } => Some(*function),
                        IrVirtualTarget::PropertyGetter(_)
                        | IrVirtualTarget::PropertySetter(_)
                        | IrVirtualTarget::DelegatedPropertyGetter { .. }
                        | IrVirtualTarget::DelegatedPropertySetter { .. } => None,
                    })
                    .or_else(|| module_target.map(ResolvedFunctionOverrideTarget::Module));
                let matches = match resolved_target {
                    Some(ResolvedFunctionOverrideTarget::External(external)) => {
                        callables
                            .callable(external)
                            .and_then(any_member_of_declaration)
                            == Some(AnyMember::ToString)
                    }
                    Some(ResolvedFunctionOverrideTarget::Module(module)) => {
                        self.module_is_any_to_string(ir, callables, Some(module), None)
                    }
                    None => false,
                };
                matches.then_some(*receiver)
            }
            IrExpr::MethodCall {
                class,
                index,
                receiver,
                args,
                ..
            } if args.is_empty() => {
                let function = ir.classes[*class as usize].methods[*index as usize];
                let callable = self.callables.get(&function).copied();
                self.module_is_any_to_string(ir, callables, callable, Some(function))
                    .then_some(*receiver)
            }
            _ => None,
        }
    }

    /// Whether the call `expression` results in a platform type, as the selected declaration
    /// states it.
    fn returns_platform_type(
        &self,
        ir: &IrFile,
        callables: &CheckedBackendCallables,
        expression: ExprId,
    ) -> bool {
        let result = match ir.expr(expression) {
            IrExpr::Call { callee, .. } => match &**callee {
                Callee::Virtual {
                    target:
                        Some(IrVirtualTarget::Function(ResolvedFunctionOverrideTarget::External(
                            external,
                        ))),
                    ..
                } => callables.callable(*external).map(|fact| fact.ret),
                Callee::Virtual {
                    module_target: Some(module),
                    ..
                } => ir
                    .referenced_module_callables
                    .get(module)
                    .map(|record| record.result),
                _ => None,
            },
            _ => None,
        };
        result.is_some_and(|result| result.platform_lower_bound() != result)
    }

    fn module_is_any_to_string(
        &self,
        ir: &IrFile,
        callables: &CheckedBackendCallables,
        callable: Option<CallableId>,
        function: Option<FunId>,
    ) -> bool {
        let mut pending = Vec::new();
        let mut seen = HashSet::default();
        if let Some(fun) = function {
            for step in self.function_overrides.get(&fun).into_iter().flatten() {
                if step.is_any_to_string {
                    return true;
                }
                pending.push(step.target);
            }
        }
        if let Some(callable) = callable {
            pending.push(ResolvedFunctionOverrideTarget::Module(callable));
        }
        while let Some(target) = pending.pop() {
            if !seen.insert(target) {
                continue;
            }
            match target {
                ResolvedFunctionOverrideTarget::External(external) => {
                    if callables
                        .callable(external)
                        .and_then(any_member_of_declaration)
                        == Some(AnyMember::ToString)
                    {
                        return true;
                    }
                }
                ResolvedFunctionOverrideTarget::Module(module) => {
                    if let Some(record) = ir.referenced_module_callables.get(&module) {
                        if record.owner.is_some_and(|owner| {
                            is_any_to_string(owner, &record.name, &record.parameters, record.result)
                        }) {
                            return true;
                        }
                        for overridden in &record.overridden_declarations {
                            if is_any_to_string(
                                overridden.owner,
                                &overridden.name,
                                &overridden.parameters,
                                overridden.result,
                            ) {
                                return true;
                            }
                            pending.push(overridden.target);
                        }
                    }
                    for step in self.module_overrides.get(&module).into_iter().flatten() {
                        if step.is_any_to_string {
                            return true;
                        }
                        pending.push(step.target);
                    }
                    if let Some(&fun) = ir.checked_callable_functions.get(&module) {
                        for step in self.function_overrides.get(&fun).into_iter().flatten() {
                            if step.is_any_to_string {
                                return true;
                            }
                            pending.push(step.target);
                        }
                    }
                }
            }
        }
        false
    }
}

fn is_any_to_string(owner: TypeName, name: &str, params: &[Ty], ret: Ty) -> bool {
    AnyMember::of_signature(owner == wk::any(), name, None, params, ret, &[], |_| false)
        == Some(AnyMember::ToString)
}

#[cfg(test)]
pub(crate) fn test_any_to_string_callables(
    id: krusty::fir::ExternalCallableId,
) -> CheckedBackendCallables {
    tests::any_to_string_callables(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::fir::{DeclarationFlags, ExternalCallableId, ResolvedFunctionOverrideTarget};
    use krusty::ir::{
        IrClass, IrClassifierKind, IrConcatForm, IrFunction, IrFunctionOverride, IrModuleCallable,
        IrModuleSource, IrOverriddenFunction, IrStaticPlacement, IrSuperCallKind,
    };
    use krusty::libraries::{
        ExternalCallableKind, ExternalCallableRealization, LibraryCallable, MemberRealization,
    };
    use krusty::symbol_source::SymbolSource;
    use krusty::types::{type_name, OverriddenDeclaration, SemanticCallableOwner, Visibility};

    struct ExternalTable(HashMap<ExternalCallableId, ExternalCallableRealization>);

    impl SymbolSource for ExternalTable {
        fn external_callable(
            &self,
            identity: ExternalCallableId,
        ) -> Option<ExternalCallableRealization> {
            self.0.get(&identity).cloned()
        }
    }

    fn freeze_externals(ir: &IrFile, externals: &ExternalTable) -> CheckedBackendCallables {
        let mut stub = IrFile::default();
        stub.external_overridden_declarations = ir.external_overridden_declarations.clone();
        for &target in externals.0.keys() {
            stub.add_expr(IrExpr::Call {
                callee: Box::new(Callee::External {
                    delegated_forwarder: None,
                    target,
                    default_provider: None,
                    params: Vec::new(),
                    ret: Ty::String,
                    substitutions: Vec::new(),
                    defaults: Vec::new(),
                    extension_receiver_parameter: None,
                    operator: None,
                }),
                dispatch_receiver: None,
                args: Vec::new(),
            });
        }
        CheckedBackendCallables::freeze(&stub, externals).expect("frozen externals")
    }

    pub(super) fn any_to_string_callables(id: ExternalCallableId) -> CheckedBackendCallables {
        let mut externals = ExternalTable(HashMap::default());
        externals.0.insert(
            id,
            ext_realization(wk::any(), "toString", Vec::new(), Vec::new()),
        );
        freeze_externals(&IrFile::default(), &externals)
    }

    fn ext_realization(
        owner: TypeName,
        name: &str,
        params: Vec<Ty>,
        overridden: Vec<OverriddenDeclaration>,
    ) -> ExternalCallableRealization {
        let mut callable = LibraryCallable::library(
            owner,
            name,
            params,
            Ty::String,
            Ty::String,
            "()Ljava/lang/String;",
        );
        callable.overridden_declarations = overridden.into();
        ExternalCallableRealization {
            callable,
            kind: ExternalCallableKind::Member,
            declaration_owner: Some(SemanticCallableOwner::Classifier(owner)),
            parameter_identities: Box::new([]),
            declaration_signature: None,
            dependency_callable: None,
            direct_c_function: None,
            struct_member: None,
            klib_body_companion_receiver: None,
            klib_body_type_parameters: Box::new([]),
            klib_body_declaration_modifiers: None,
            klib_body_class_contract: None,
            klib_body_accessor: None,
            klib_body_vararg_index: None,
            klib_body_parameter_defaults: None,
            declares_parameter_defaults: false,
            default_parameters: Default::default(),
            composable_parameters: Default::default(),
            synthetic_parameters: Default::default(),
            klib_compiled_function_parameters: None,
            target_scheme: None,
            companion_extension: false,
        }
    }

    #[test]
    fn recognizes_any_tostring_and_overrides_by_signature_without_roles() {
        let mut ir = IrFile::default();
        let recv_a = ir.add_expr(IrExpr::GetValue(0));
        let recv_b = ir.add_expr(IrExpr::GetValue(1));
        let recv_c = ir.add_expr(IrExpr::GetValue(2));
        let recv_d = ir.add_expr(IrExpr::GetValue(3));
        let recv_e = ir.add_expr(IrExpr::GetValue(4));

        let ext_any = ExternalCallableId::from_raw(9);
        let ext_override = ExternalCallableId::from_raw(10);
        let ext_extension = ExternalCallableId::from_raw(11);
        let mut externals = ExternalTable(HashMap::default());
        externals.0.insert(
            ext_any,
            ext_realization(wk::any(), "toString", Vec::new(), Vec::new()),
        );
        externals.0.insert(
            ext_override,
            ext_realization(
                type_name("sample/ExternalBox"),
                "toString",
                Vec::new(),
                Vec::new(),
            ),
        );
        ir.external_overridden_declarations.by_callable.insert(
            ext_override,
            Box::new([OverriddenDeclaration {
                owner: wk::any(),
                name: "toString".to_string().into(),
                receiver: None,
                params: Box::new([]),
                ret: Ty::String,
            }]),
        );
        let mut ext_fn = ext_realization(
            type_name("sample/Helper"),
            "toString",
            Vec::new(),
            Vec::new(),
        );
        ext_fn.kind = ExternalCallableKind::Extension;
        ext_fn.callable.source_receiver = Some(Ty::obj_name(wk::any()));
        externals.0.insert(ext_extension, ext_fn);

        // Module override calling External/Any.toString via overridden_declarations.
        let mod_override = CallableId::from_raw(20);
        ir.referenced_module_callables.insert(
            mod_override,
            IrModuleCallable {
                source: IrModuleSource {
                    source: krusty::fir::SourceFileId::from_raw(0),
                    package: type_name("sample"),
                },
                owner: Some(type_name("sample/Derived")),
                owner_kind: Some(IrClassifierKind::Class),
                name: "toString".to_string().into(),
                visibility: Visibility::Public,
                flags: DeclarationFlags::default(),
                parameters: Box::new([]),
                vararg_parameter: None,
                default_parameters: Box::new([]),
                type_parameters: Box::new([]),
                owner_type_parameters: Box::new([]),
                parameter_identities: Box::new([]),
                result: Ty::String,
                annotations: Box::new([]),
                placement: IrStaticPlacement::Package,
                overridden_results: Box::new([]),
                overridden_declarations: Box::new([IrOverriddenFunction {
                    target: ResolvedFunctionOverrideTarget::External(ext_override),
                    owner: wk::any(),
                    name: "toString".into(),
                    parameters: Box::new([]),
                    result: Ty::String,
                }]),
            },
        );
        let derived = type_name("sample/Derived");
        let fun_id = ir.add_fun(IrFunction {
            name: "toString".to_string(),
            param_checks: Vec::new(),
            params: Vec::new(),
            ret: Ty::String,
            body: None,
            is_static: false,
            dispatch_receiver: Some(derived),
        });
        ir.checked_callable_functions.insert(mod_override, fun_id);
        let mut cls = IrClass::synthetic(derived);
        cls.methods.push(fun_id);
        ir.classes.push(cls);

        // Same-file module override recorded only in `ir.function_overrides` (not in
        // `ir.referenced_module_callables`).
        let same_file_owner = type_name("sample/LocalOverride");
        let same_file_override = CallableId::from_raw(21);
        ir.function_overrides.insert(
            same_file_owner,
            vec![IrFunctionOverride {
                implementation: ResolvedFunctionOverrideTarget::Module(same_file_override),
                implementation_function: None,
                implementation_owner: same_file_owner,
                overridden: ResolvedFunctionOverrideTarget::External(ext_any),
                overridden_owner: wk::any(),
                overridden_semantic_role: None,
                collection_barrier: None,
                overridden_is_interface: false,
                name: "toString".to_string(),
                declared_parameters: Vec::new(),
                declared_result: Ty::String,
                applied_parameters: Vec::new(),
                applied_result: Ty::String,
                implementation_parameters: Vec::new(),
                implementation_parameter_identities: Vec::new(),
                overridden_parameter_identities: Vec::new(),
                implementation_result: Ty::String,
                suspend: false,
                has_kotlin_superclass_override: false,
                depth: 1,
            }],
        );

        let direct_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: wk::any(),
                name: "toString".to_string(),
                descriptor: "()Ljava/lang/String;".to_string(),
                params: None,
                interface: false,
                module_target: None,
                target: Some(IrVirtualTarget::Function(
                    ResolvedFunctionOverrideTarget::External(ext_any),
                )),
            }),
            dispatch_receiver: Some(recv_a),
            args: Vec::new(),
        });
        let ext_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: type_name("sample/ExternalBox"),
                name: "toString".to_string(),
                descriptor: "()Ljava/lang/String;".to_string(),
                params: None,
                interface: false,
                module_target: None,
                target: Some(IrVirtualTarget::Function(
                    ResolvedFunctionOverrideTarget::External(ext_override),
                )),
            }),
            dispatch_receiver: Some(recv_b),
            args: Vec::new(),
        });
        let mod_method_call = ir.add_expr(IrExpr::MethodCall {
            class: 0,
            index: 0,
            receiver: recv_c,
            args: Vec::new(),
            type_arguments: Box::default(),
        });
        let same_file_virtual_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: same_file_owner,
                name: "toString".to_string(),
                descriptor: "()Ljava/lang/String;".to_string(),
                params: None,
                interface: false,
                module_target: Some(same_file_override),
                target: None,
            }),
            dispatch_receiver: Some(recv_e),
            args: Vec::new(),
        });
        let unlinked_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: wk::any(),
                name: "toString".to_string(),
                descriptor: "()Ljava/lang/String;".to_string(),
                params: None,
                interface: false,
                module_target: None,
                target: None,
            }),
            dispatch_receiver: Some(recv_d),
            args: Vec::new(),
        });
        let super_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Super {
                qualifier: wk::java_object(),
                owner: wk::java_object(),
                dispatch_owner: derived,
                enclosing_dispatch: false,
                kind: IrSuperCallKind::Function,
                name: "toString".to_string(),
                params: Vec::new(),
                ret: Ty::String,
                interface: false,
                realization: MemberRealization::Dispatch,
                descriptor: "()Ljava/lang/String;".to_string(),
                declaration: None,
                delegated_results: None,
                defaults: Vec::new(),
                source_member: None,
            }),
            dispatch_receiver: Some(recv_d),
            args: Vec::new(),
        });
        let ext_receiver_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::External {
                delegated_forwarder: None,
                target: ext_extension,
                default_provider: None,
                params: vec![Ty::obj_name(wk::any())],
                ret: Ty::String,
                substitutions: Vec::new(),
                defaults: Vec::new(),
                extension_receiver_parameter: None,
                operator: None,
            }),
            dispatch_receiver: None,
            args: vec![recv_d],
        });
        let wrong_arg = ir.add_expr(IrExpr::UnitInstance);
        let wrong_sig = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: type_name("kotlin/Int"),
                name: "toString".to_string(),
                descriptor: "(I)Ljava/lang/String;".to_string(),
                params: None,
                interface: false,
                module_target: None,
                target: None,
            }),
            dispatch_receiver: Some(recv_d),
            args: vec![wrong_arg],
        });

        let concat = ir.add_expr(IrExpr::StringConcat(
            vec![
                direct_call,
                ext_call,
                mod_method_call,
                same_file_virtual_call,
                unlinked_call,
                super_call,
                ext_receiver_call,
                wrong_sig,
            ],
            IrConcatForm::Template,
        ));
        let callables = freeze_externals(&ir, &externals);
        flatten_to_string_operands(&mut ir, &callables);

        let IrExpr::StringConcat(parts, _) = ir.expr(concat) else {
            panic!("expected StringConcat");
        };
        assert_eq!(
            parts,
            &[
                recv_a,
                recv_b,
                recv_c,
                recv_e,
                unlinked_call,
                super_call,
                ext_receiver_call,
                wrong_sig,
            ]
        );
    }
}

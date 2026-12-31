//! The calls a generated forwarder makes on the delegate value's own static type.
//!
//! kotlinc's forwarder for `class L : List<String> by ArrayList<String>()` stores the delegate in a
//! field of the delegate expression's type and calls the member of that type which overrides the
//! delegated declaration: `ArrayList<String>.get`, realized on `ArrayList`. The forwarder's
//! declared result is the delegated declaration's, so kotlinc's implicit not-null cast
//! (`Fir2IrImplicitCastInserter.insertSpecialCast`) checks a delegate result that is flexible or
//! enhanced to not-null whenever that declared result rejects `null`.
//!
//! The Pass-1 forwarding plan is selected from the interface before any body is checked; this
//! module selects the delegate-side calls once the checker knows the delegate value's type. It
//! starts from the stable declaration identity the plan recorded and selects the delegate member
//! that overrides it under the shared override input-shape relation
//! ([`crate::symbol_resolver::function_input_shapes_match`]), so a same-named member of another
//! slot (`fun <T : Any> f(t: T)` beside `fun <T : CharSequence> f(t: T)`) is never a candidate.

use crate::fir::{
    ResolvedDelegateCall, ResolvedDelegateMemberCalls, ResolvedDelegatedCallTarget,
    ResolvedDelegatedFunction, ResolvedDelegatedMember, ResolvedDelegatedModuleTarget,
    ResolvedDelegatedProperty, ResolvedFunctionOverrideTarget, ResolvedInterfaceDelegation,
    ResolvedModuleIndex,
};
use crate::libraries::{FunctionInfo, PropKind, PropertyInfo, ResultEnhancement};
use crate::resolve::override_plans;
use crate::resolve::platform_value_narrowing::expected_type_rejects_null;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind};

use super::{
    applied_owner_type, applied_property_receiver, applied_property_signature, effective_function,
    effective_property, function_call, property_call, PropertyCallShape, PropertyDeclarations,
};
use crate::resolve::override_plans::realizers::{
    can_realize_interface_member, can_realize_interface_property,
};

/// Select, for every forwarder of `delegation`, the call it makes on a delegate of type
/// `delegate`.
pub(in crate::resolve) fn delegate_member_calls(
    source: &dyn SymbolSource,
    declarations: &PropertyDeclarations<'_>,
    delegation: &ResolvedInterfaceDelegation,
    delegate: Ty,
) -> Option<Box<[ResolvedDelegateMemberCalls]>> {
    let index = declarations.index;
    let interface = delegation.interface.get();
    // A type-parameter delegate offers its bound's members.
    let mut delegate = delegate.non_null();
    while let TyKind::TyParam(_, bound) | TyKind::Var(_, bound) = delegate.kind() {
        delegate = bound.non_null();
    }
    if !matches!(delegate.kind(), TyKind::Obj(..)) {
        return Some(
            delegation
                .members
                .iter()
                .map(|member| match member {
                    ResolvedDelegatedMember::Function(function) => {
                        ResolvedDelegateMemberCalls::Function(unchanged(&function.call))
                    }
                    ResolvedDelegatedMember::Property(property) => unchanged_property(property),
                })
                .collect(),
        );
    }
    delegation
        .members
        .iter()
        .map(|member| {
            let calls = match member {
                ResolvedDelegatedMember::Function(function) => {
                    delegate_function_call(source, index, interface, delegate, function)
                        .map(ResolvedDelegateMemberCalls::Function)
                }
                ResolvedDelegatedMember::Property(property) => {
                    delegate_property_calls(source, declarations, interface, delegate, property)
                }
            };
            crate::trace_compiler!(
                "resolve",
                "delegate member calls delegate={delegate:?} member={member:?} calls={calls:?}",
            );
            calls
        })
        .collect()
}

/// The interface declaration's own call, unchecked: what a delegate offering no more specific
/// member forwards to.
fn unchanged(call: &crate::fir::ResolvedDelegatedCall) -> ResolvedDelegateCall {
    ResolvedDelegateCall {
        call: call.clone(),
        result_check: None,
    }
}

fn unchanged_property(property: &ResolvedDelegatedProperty) -> ResolvedDelegateMemberCalls {
    ResolvedDelegateMemberCalls::Property {
        getter: unchanged(&property.getter),
        setter: property.setter.as_ref().map(unchanged),
    }
}

/// The forwarded declaration as the delegate's own supertype applies it, selected by the stable
/// identity the forwarding plan recorded.
///
/// kotlinc's `findDelegateToSymbol` relates declarations, not the interface's type arguments: a
/// delegate may implement the interface with other arguments (`InOutBase<D, D>` delegating
/// `InOutBase<D, A>`), so the declaration is read through the delegated interface as the delegate's
/// own hierarchy applies it, substituted exactly as the delegate's members are. Member lookup only
/// enumerates that view; the declaration is the one carrying the plan's identity.
fn forwarded_declaration(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    interface: Ty,
    delegate: Ty,
    forwarded: &ResolvedDelegatedFunction,
) -> Option<FunctionInfo> {
    // The plan's first obligation is the declaration its call targets.
    let declaration = forwarded.overridden.first()?;
    let called = match &forwarded.call.target {
        ResolvedDelegatedCallTarget::Module {
            target: ResolvedDelegatedModuleTarget::Function(callable),
            ..
        } => ResolvedFunctionOverrideTarget::Module(*callable),
        ResolvedDelegatedCallTarget::External(identity) => {
            ResolvedFunctionOverrideTarget::External(*identity)
        }
        ResolvedDelegatedCallTarget::Module { .. } => return None,
    };
    if declaration.target != called {
        return None;
    }
    let applied_interface =
        applied_owner_type(source, delegate, interface.kotlin_class_internal()?)?;
    // A HIDDEN-deprecated declaration is still a member the delegate forwards.
    let declared = crate::symbol_resolver::member_declarations_in_hierarchy(
        source,
        applied_interface,
        &forwarded.name,
    );
    let function = declared.functions().iter().find(|function| {
        override_plans::function_target(index, function) == Some(declaration.target)
    })?;
    // The plan recorded the declaration's own type parameters; a view that disagrees has lost
    // them, and comparing it as non-generic would admit another declaration's override.
    let formals = function
        .generic_sig
        .as_ref()
        .map_or(0, |signature| signature.formals.len());
    (formals == forwarded.type_parameters.len()).then(|| function.clone())
}

fn forwarded_property_declaration(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    interface: Ty,
    delegate: Ty,
    forwarded: &ResolvedDelegatedProperty,
) -> Option<PropertyInfo> {
    let declaration = forwarded.overridden.first()?;
    let applied_interface =
        applied_owner_type(source, delegate, interface.kotlin_class_internal()?)?;
    // A HIDDEN-deprecated declaration is still a member the delegate forwards.
    let declared = crate::symbol_resolver::member_declarations_in_hierarchy(
        source,
        applied_interface,
        &forwarded.name,
    );
    let property = declared.properties().iter().find(|property| {
        override_plans::property_declaration(index, property)
            .is_some_and(|declared| declared.target == declaration.target)
    })?;
    (property.formals.len() == forwarded.type_parameters.len()).then(|| property.clone())
}

fn delegate_function_call(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    interface: Ty,
    delegate: Ty,
    forwarded: &ResolvedDelegatedFunction,
) -> Option<ResolvedDelegateCall> {
    let declaration = forwarded_declaration(source, index, interface, delegate, forwarded)?;
    let available =
        crate::symbol_resolver::member_declarations_in_hierarchy(source, delegate, &forwarded.name);
    let candidates = available.functions().iter().filter(|function| {
        function.kind == declaration.kind
            && can_realize_interface_member(function.visibility)
            && crate::symbol_resolver::function_override_input_slots_match(
                source,
                &declaration,
                function,
            )
    });
    let selected = effective_function(source, index, delegate, candidates)?;
    let call = function_call(source, index, delegate, selected)?;
    let unchecked = selected.call_sig.result_enhancement == ResultEnhancement::NotNull
        || selected
            .ret
            .apply(selected.callable.ret)
            .is_platform_nullable();
    let result_check = (unchecked && expected_type_rejects_null(forwarded.call.result.get()))
        .then(|| format!("{}(...)", forwarded.name).into_boxed_str());
    Some(ResolvedDelegateCall { call, result_check })
}

fn delegate_property_calls(
    source: &dyn SymbolSource,
    declarations: &PropertyDeclarations<'_>,
    interface: Ty,
    delegate: Ty,
    forwarded: &ResolvedDelegatedProperty,
) -> Option<ResolvedDelegateMemberCalls> {
    let index = declarations.index;
    let declaration =
        forwarded_property_declaration(source, index, interface, delegate, forwarded)?;
    let available =
        crate::symbol_resolver::member_declarations_in_hierarchy(source, delegate, &forwarded.name);
    let candidates = available.properties().iter().filter(|property| {
        can_realize_interface_property(property)
            && crate::symbol_resolver::property_override_input_slots_match(
                source,
                &declaration,
                property,
            )
    });
    let (getter, setter) = effective_property(source, declarations, delegate, candidates)?;
    let (context_parameters, property_type) =
        applied_property_signature(source, declarations, delegate, getter)?;
    if context_parameters.len() != forwarded.context_parameters.len() {
        return None;
    }
    let extension_receiver = match getter.kind {
        PropKind::Member => None,
        PropKind::MemberExtension => {
            Some(applied_property_receiver(source, index, delegate, getter)?)
        }
        PropKind::Extension | PropKind::TopLevel => return None,
    };
    let shape = |setter| PropertyCallShape {
        setter,
        context_parameters: &context_parameters,
        extension_receiver,
        property_type,
    };
    // A Java read is flexible, or enhanced from the builtin property it realizes.
    let unchecked =
        property_type.is_platform_nullable() || getter.getter.enhanced_result.marks.head();
    // A forwarded interface property is always a Kotlin property getter (`<get-name>(...)`), even
    // when the selected delegate implementation is a Java accessor.
    let result_check = (unchecked && expected_type_rejects_null(forwarded.ty.get())).then(|| {
        crate::libraries::PropertyProducer::KotlinAccessor
            .platform_check_name(&forwarded.name, None)
            .into_boxed_str()
    });
    let getter_call = ResolvedDelegateCall {
        call: property_call(declarations, delegate, getter, shape(false))?,
        result_check,
    };
    let setter_call = match (&forwarded.setter, setter) {
        (None, _) => None,
        (Some(_), Some(setter)) => Some(ResolvedDelegateCall {
            call: property_call(declarations, delegate, setter, shape(true))?,
            result_check: None,
        }),
        (Some(_), None) => return None,
    };
    Some(ResolvedDelegateMemberCalls::Property {
        getter: getter_call,
        setter: setter_call,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fir::{
        ExternalCallableId, PlatformMember, ResolvedDelegatedCall,
        ResolvedDelegatedPropertyDeclaration, ResolvedInterfaceDelegateSource,
        ResolvedPropertyOverrideTarget, ResolvedTy,
    };
    use crate::libraries::{
        Callables, ClassifierAccess, LibraryCallable, LibraryType, PropKind, PropertyInfo,
        PropertyProducer, PropertyReadStability, PropertySet, ResolvedSymbols, TypeKind,
    };
    use crate::symbol_source::SymbolNamespace;
    use crate::types::{type_name, TypeName, Visibility};
    use std::sync::Arc;

    struct DelegationPropertySource {
        interface: TypeName,
        delegate: TypeName,
        include_public_java_accessor: bool,
    }

    fn size_property(
        owner: TypeName,
        owner_is_interface: bool,
        visibility: Visibility,
        producer: PropertyProducer,
        external_id: u32,
    ) -> PropertyInfo {
        let mut getter =
            LibraryCallable::library(owner, "size", Vec::new(), Ty::Int, Ty::Int, "()I");
        getter.owner_is_interface = owner_is_interface;
        getter.external_identity = Some(ExternalCallableId::from_raw(external_id));
        PropertyInfo {
            stores_backing_field: false,
            return_value_status: None,
            name: "size".to_string(),
            kind: PropKind::Member,
            receiver: Some(Ty::obj_name(owner)),
            associated_classifier: None,
            associated_access_owner: None,
            companion_associated: false,
            formals: Vec::new(),
            ty: Ty::Int,
            context_count: 0,
            context_param_names: Vec::new(),
            context_parameter_identities: Vec::new(),
            getter,
            setter: None,
            setter_visibility: visibility,
            setter_parameter_name: None,
            is_const: false,
            implicit_integer_coercion: false,
            compile_time_constant: None,
            metadata_constant_read: false,
            deprecated_hidden: false,
            accessor_availability: Default::default(),
            is_final: false,
            visibility,
            owner,
            receiver_rank: 0,
            source_key: None,
            stable_declaration: None,
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            producer,
            read_stability: PropertyReadStability::Unstable,
        }
    }

    impl SymbolSource for DelegationPropertySource {
        fn symbols(&self, namespace: SymbolNamespace, name: &str) -> Arc<ResolvedSymbols> {
            let mut result = ResolvedSymbols::default();
            if let Some(classifier) = namespace.existing_classifier(name) {
                if classifier == self.interface {
                    let mut decl = LibraryType::declaration_header();
                    decl.kind = TypeKind::Interface;
                    decl.access = ClassifierAccess::Public;
                    let overloads = vec![size_property(
                        self.interface,
                        true,
                        Visibility::Public,
                        PropertyProducer::KotlinAccessor,
                        1,
                    )];
                    decl.declared_callable_order.push("size".to_string());
                    decl.declared_callables.insert(
                        "size".to_string(),
                        Callables::Properties(PropertySet { overloads }),
                    );
                    result.classifier_name = Some(classifier);
                    result.classifier = Some(Arc::new(decl));
                } else if classifier == self.delegate {
                    let mut decl = LibraryType::declaration_header();
                    decl.kind = TypeKind::Class;
                    decl.access = ClassifierAccess::Public;
                    decl.supertypes = vec![self.interface].into();
                    decl.supertype_templates = vec![Ty::obj_name(self.interface)];
                    let mut overloads = vec![
                        size_property(
                            self.delegate,
                            false,
                            Visibility::Private,
                            PropertyProducer::Field,
                            2,
                        ),
                        size_property(
                            self.delegate,
                            false,
                            Visibility::PackagePrivate,
                            PropertyProducer::Field,
                            3,
                        ),
                        size_property(
                            self.delegate,
                            false,
                            Visibility::Public,
                            PropertyProducer::Field,
                            4,
                        ),
                        size_property(
                            self.delegate,
                            false,
                            Visibility::Private,
                            PropertyProducer::KotlinAccessor,
                            5,
                        ),
                        size_property(
                            self.delegate,
                            false,
                            Visibility::PackagePrivate,
                            PropertyProducer::JavaAccessor,
                            6,
                        ),
                    ];
                    if self.include_public_java_accessor {
                        overloads.push(size_property(
                            self.delegate,
                            false,
                            Visibility::Public,
                            PropertyProducer::JavaAccessor,
                            7,
                        ));
                    }
                    decl.declared_callable_order.push("size".to_string());
                    decl.declared_callables.insert(
                        "size".to_string(),
                        Callables::Properties(PropertySet { overloads }),
                    );
                    result.classifier_name = Some(classifier);
                    result.classifier = Some(Arc::new(decl));
                }
            }
            Arc::new(result)
        }
    }

    fn size_delegation(interface: TypeName) -> ResolvedInterfaceDelegation {
        let int_ty = ResolvedTy::new(Ty::Int).expect("resolved Int");
        let iface_ty = ResolvedTy::new(Ty::obj_name(interface)).expect("resolved interface");
        let getter_call = ResolvedDelegatedCall {
            target: ResolvedDelegatedCallTarget::External(ExternalCallableId::from_raw(1)),
            receiver: iface_ty,
            parameters: Box::new([]),
            result: int_ty,
            declared_result: Some(int_ty),
            suspend: false,
            extension_receiver_parameter: None,
        };
        let prop = ResolvedDelegatedProperty {
            overridden: Box::new([ResolvedDelegatedPropertyDeclaration {
                target: ResolvedPropertyOverrideTarget::External(ExternalCallableId::from_raw(1)),
                external_property: None,
                owner: interface,
                ty: int_ty,
                applied_ty: int_ty,
                receiver: None,
                setter_value: None,
                interface: true,
                depth: 0,
                return_value_status: None,
                getter_has_body: false,
                setter_has_body: false,
                declaration_owner: Some(interface),
                getter_platform: PlatformMember {
                    name: "getSize".into(),
                    parameters: Box::new([]),
                    result: Ty::Int,
                },
                setter_platform: None,
            }]),
            name: "size".into(),
            type_parameters: Box::new([]),
            context_parameters: Box::new([]),
            ty: int_ty,
            getter: getter_call,
            setter: None,
        };
        ResolvedInterfaceDelegation {
            interface: iface_ty,
            source: ResolvedInterfaceDelegateSource::ConstructorBodyInitializer,
            delegate_line: None,
            actual_surface_source: None,
            members: Box::new([ResolvedDelegatedMember::Property(prop)]),
            error_signature_declarations: Box::new([]),
        }
    }

    #[test]
    fn delegate_property_calls_skip_fields_and_inaccessible_properties() {
        let interface = type_name("test/I");
        let delegate = type_name("test/D");
        let index = ResolvedModuleIndex::default();
        let delegation = size_delegation(interface);

        let without_public_accessor = DelegationPropertySource {
            interface,
            delegate,
            include_public_java_accessor: false,
        };
        let calls = delegate_member_calls(
            &without_public_accessor,
            &PropertyDeclarations::published(&index),
            &delegation,
            Ty::obj_name(delegate),
        )
        .expect("resolved calls");
        match &calls[0] {
            ResolvedDelegateMemberCalls::Property {
                getter,
                setter: None,
            } => {
                assert!(matches!(
                    getter.call.target,
                    ResolvedDelegatedCallTarget::External(id) if id == ExternalCallableId::from_raw(1)
                ));
            }
            other => panic!("unexpected call selection: {other:?}"),
        }

        let with_public_accessor = DelegationPropertySource {
            interface,
            delegate,
            include_public_java_accessor: true,
        };
        let calls = delegate_member_calls(
            &with_public_accessor,
            &PropertyDeclarations::published(&index),
            &delegation,
            Ty::obj_name(delegate),
        )
        .expect("resolved calls");
        match &calls[0] {
            ResolvedDelegateMemberCalls::Property {
                getter,
                setter: None,
            } => {
                assert!(matches!(
                    getter.call.target,
                    ResolvedDelegatedCallTarget::External(id) if id == ExternalCallableId::from_raw(7)
                ));
            }
            other => panic!("unexpected call selection: {other:?}"),
        }
    }

    use crate::diag::DiagSink;
    use crate::features::Session;
    use crate::libraries::EmptySymbolSource;
    use crate::source::SourceInput;

    #[test]
    fn delegate_calls_select_concrete_member_extensions() {
        let source = r#"
class Key
class Tag
class Value
interface Base {
    fun Key.extFun(): Value
    fun Tag.extFun(): Value
    val Key.extProp: Value
    var Tag.extVar: Value
}
class Impl : Base {
    override fun Key.extFun(): Value = Value()
    override fun Tag.extFun(): Value = Value()
    override val Key.extProp: Value get() = Value()
    override var Tag.extVar: Value
        get() = Value()
        set(value) {}
}
class Derived(val d: Impl) : Base by d
"#;
        let inputs = [SourceInput::kotlin(source).with_file_stem("DelegateExt")];
        let mut diagnostics = DiagSink::new();
        let analysis = crate::frontend::analyze_source_set_in(
            &inputs,
            crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
            &Session::default(),
            &mut diagnostics,
        );
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let index = analysis
            .streamed
            .as_ref()
            .expect("streamed module")
            .module
            .index();
        let derived = (0..index.declaration_count())
            .map(|raw| crate::fir::DeclarationId::from_raw(raw as u32))
            .filter_map(|declaration| index.classifier_header(declaration))
            .find(|classifier| classifier.classifier.matches("Derived"))
            .expect("Derived classifier header");
        let delegation = derived
            .interface_delegations
            .first()
            .expect("Derived interface delegation");
        let module_source = crate::fir::StreamedModuleSymbols::for_file(index, 0);
        let calls = delegate_member_calls(
            &module_source,
            &PropertyDeclarations::published(index),
            delegation,
            Ty::obj("Impl"),
        )
        .expect("delegate member calls");
        assert_eq!(delegation.members.len(), 4);
        assert_eq!(calls.len(), 4);

        let impl_owner = crate::types::type_name("Impl");
        let assert_impl_module = |call: &ResolvedDelegateCall, expected_receiver: Ty| {
            assert_eq!(call.call.extension_receiver_parameter, Some(0));
            assert_eq!(
                call.call.parameters.first().copied().map(ResolvedTy::get),
                Some(expected_receiver)
            );
            match &call.call.target {
                ResolvedDelegatedCallTarget::Module {
                    owner, interface, ..
                } => {
                    assert_eq!(*owner, impl_owner);
                    assert!(!*interface);
                }
                other => panic!("expected concrete module target, got {other:?}"),
            }
        };

        for (member, call) in delegation.members.iter().zip(calls.iter()) {
            match (member, call) {
                (
                    ResolvedDelegatedMember::Function(function),
                    ResolvedDelegateMemberCalls::Function(selected),
                ) => {
                    let expected_receiver = function.call.parameters[0].get();
                    assert_impl_module(selected, expected_receiver);
                }
                (
                    ResolvedDelegatedMember::Property(property),
                    ResolvedDelegateMemberCalls::Property { getter, setter },
                ) => {
                    let expected_receiver = property.getter.parameters[0].get();
                    assert_impl_module(getter, expected_receiver);
                    if property.name.as_ref() == "extVar" {
                        let setter = setter.as_ref().expect("setter delegate call");
                        assert_impl_module(setter, expected_receiver);
                    } else {
                        assert!(setter.is_none());
                    }
                }
                other => panic!("unexpected member/call pair: {other:?}"),
            }
        }
    }
}

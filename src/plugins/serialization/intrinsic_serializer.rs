//! The serializer kotlinx's `serializer<T>()` intrinsic produces for a checked type, planned in the
//! frontend and realized here.
//!
//! kotlinc's `SerializationJvmIrIntrinsicSupport.generateSerializerForType` takes a fast path first:
//! when T's companion (or T itself, as a `@Serializable object`) declares the
//! `serializer(KSerializer<T1>, …): KSerializer<T<T1, …>>` accessor, it calls that accessor with an
//! intrinsic serializer for each type argument — whatever serializer the class's own
//! `@Serializable(with = …)` names. Only a type without the accessor takes the general lookup. A
//! nullable type wraps the result in `.nullable`.
//!
//! The accessor is SELECTED in the frontend, from the declarations the resolver publishes with their
//! stable identities, by the declaration's full semantic signature. The plan carries that identity
//! as a synthesized call, so lowering realizes the exact declaration; nothing here looks a member up
//! again.

use crate::ir::{ExprId, IrExpr, IrFile};
use crate::plugins::{
    FrontendExpressionContext, FrontendResolvedSingletonCall, FrontendSelectedCall, PluginContext,
    PluginExpressionPlan, PluginMarkerStub, PluginOperationPlan, PluginReifiedMarker,
    PluginSynthesizedOperand,
};
use crate::types::{type_name, Ty, TyKind, TypeName};

use super::constructed_standard_serializers::constructed_standard_serializer;
use super::{kserializer_of, wrap_nullable_serializer, KSERIALIZER_FQ, SERIALIZABLE_FQ};

/// The member name the intrinsic's fast path calls.
pub(super) const ACCESSOR_NAME: &str = "serializer";

const CONSTRUCTED: &str = "constructedSerializer";
const NULLABLE: &str = "nullableSerializer";
const GENERAL: &str = "typeSerializer";
const MODULE_RECEIVER: &str = "moduleSerializer";
const SERIALIZERS_MODULE_FQ: &str = "kotlinx/serialization/modules/SerializersModule";

/// Plan a `kotlinx.serialization.serializer<T>()` intrinsic call directly into the synthesized
/// serializer expression it selects, without emitting a placeholder call referencing the
/// `SerializersKt` file facade. The `SerializersModule.serializer<T>()` form is the same intrinsic:
/// kotlinc evaluates its receiver, drops it, and builds the serializer the same way.
pub(super) fn plan_call(
    ctx: &FrontendExpressionContext<'_>,
    call: &FrontendSelectedCall,
) -> Option<PluginExpressionPlan> {
    let signature = call.generic_sig.as_ref()?;
    if call.implementation.is_some()
        || call.implicit_receiver.is_some()
        || call.top_level_package != Some(type_name("kotlinx/serialization"))
        || call.name != ACCESSOR_NAME
        || !call.params.is_empty()
        || !call.inline.can_inline()
        || signature.formals.len() != 1
        || !signature.params.is_empty()
        || signature.ret.kotlin_class_internal() != Some(type_name(KSERIALIZER_FQ))
    {
        return None;
    }
    let [Some(serialized)] = call.type_arguments.as_slice() else {
        return None;
    };
    let operand = plan(ctx, *serialized)?;
    if !general_leaves_supported(ctx, &operand) {
        return None;
    }
    match (call.explicit_receiver, signature.receiver) {
        (None, None) => Some(PluginExpressionPlan::Synthesized(operand)),
        (Some((receiver, receiver_ty)), Some(declared))
            if declared.kotlin_class_internal() == Some(type_name(SERIALIZERS_MODULE_FQ)) =>
        {
            Some(PluginExpressionPlan::Operation(PluginOperationPlan {
                plugin: "serialization",
                operation: MODULE_RECEIVER,
                data: Vec::new(),
                types: Vec::new(),
                implicit_receiver: false,
                operands: vec![(receiver, receiver_ty)],
                synthesized: vec![operand],
            }))
        }
        _ => None,
    }
}

/// The stubs kotlinx.serialization's library bodies leave for `serializer<T>()` (the reified
/// `kotlinx.serialization.serializer` inline functions): kotlinc's
/// `SerializationJvmIrIntrinsicSupport.rewritePluginDefinedOperationMarker` removes each stub and
/// puts the intrinsic serializer of `T` there. The `withModule` form's stub reads the module the
/// body stored before the marker; the intrinsic ignores it.
const MARKER_STUBS: &[PluginMarkerStub] = &[
    PluginMarkerStub {
        marker: "kotlinx.serialization.serializer.simple",
        consumed: 1,
        reads_loaded_operand: false,
    },
    PluginMarkerStub {
        marker: "kotlinx.serialization.serializer.withModule",
        consumed: 3,
        reads_loaded_operand: true,
    },
];

/// The marker a dependency's `serializer<T>()` declaration is, when `callable` is one of the two
/// inline functions a library body calls for it: the top-level `serializer<T>()` (`simple`) and
/// `SerializersModule.serializer<T>()` (`withModule`). A target that expands the library body
/// from KLIB IR finds these calls where the JVM finds the stubs.
pub(super) fn marker_of(
    callable: &crate::libraries::ExternalCallableRealization,
) -> Option<crate::ir::ReifiedMarkerFunction> {
    let library = &callable.callable;
    let signature = library.generic_sig.as_ref()?;
    if callable.declaration_owner
        != Some(crate::types::SemanticCallableOwner::Package(type_name(
            "kotlinx/serialization",
        )))
        || library.name != ACCESSOR_NAME
        || !library.inline.can_inline()
        || signature.formals.len() != 1
        || !signature.params.is_empty()
        || signature.ret.kotlin_class_internal() != Some(type_name(KSERIALIZER_FQ))
    {
        return None;
    }
    let marker = match signature.receiver {
        None => &MARKER_STUBS[0],
        Some(receiver)
            if receiver.kotlin_class_internal() == Some(type_name(SERIALIZERS_MODULE_FQ)) =>
        {
            &MARKER_STUBS[1]
        }
        Some(_) => return None,
    };
    Some(crate::ir::ReifiedMarkerFunction {
        plugin: "serialization",
        marker,
    })
}

/// Plan the serializer each reified type argument of an inline kotlinx.serialization function
/// gets where the library body asks for `serializer<T>()`.
pub(super) fn plan_markers(
    ctx: &FrontendExpressionContext<'_>,
    call: &FrontendSelectedCall,
) -> Option<Vec<PluginReifiedMarker>> {
    if !call.inline.can_inline()
        || call.name == ACCESSOR_NAME
        || !call.owner.starts_with("kotlinx/serialization")
    {
        return None;
    }
    let markers = call
        .type_arguments
        .iter()
        .enumerate()
        .filter_map(|(type_parameter, argument)| {
            let operand = plan(ctx, (*argument)?)?;
            general_leaves_supported(ctx, &operand).then_some(PluginReifiedMarker {
                type_parameter,
                argument: (*argument)?,
                stubs: MARKER_STUBS,
                operand,
            })
        })
        .collect::<Vec<_>>();
    (!markers.is_empty()).then_some(markers)
}

fn general_leaves_supported(
    ctx: &FrontendExpressionContext<'_>,
    operand: &PluginSynthesizedOperand,
) -> bool {
    match operand {
        PluginSynthesizedOperand::SingletonCall { arguments, .. } => arguments
            .iter()
            .all(|argument| general_leaves_supported(ctx, argument)),
        PluginSynthesizedOperand::Operation {
            operation,
            types,
            operands,
            ..
        } if *operation == GENERAL => {
            let [ty] = types.as_slice() else {
                return false;
            };
            operands.is_empty()
                && (super::element_serializer::builtin_element_key(ty).is_some()
                    || ty.kotlin_class_internal().is_some_and(|classifier| {
                        ctx.has_classifier_annotation(classifier, type_name(SERIALIZABLE_FQ))
                    }))
        }
        PluginSynthesizedOperand::Operation { operands, .. } => operands
            .iter()
            .all(|operand| general_leaves_supported(ctx, operand)),
    }
}

/// Plan the intrinsic serializer for `ty`. `None` when no serializer can be planned: a star
/// projection (kotlinc emits a throw), or a classifier whose singleton declares more than one
/// matching accessor.
pub(super) fn plan(
    ctx: &FrontendExpressionContext<'_>,
    ty: Ty,
) -> Option<PluginSynthesizedOperand> {
    let checked = ty.non_null();
    let classifier = checked.kotlin_class_internal()?;
    let arguments = checked
        .type_args()
        .iter()
        .map(|argument| match argument.kind() {
            TyKind::StarProjection(_) => None,
            TyKind::OutProjection(inner) | TyKind::InProjection(inner) => Some(inner),
            _ => Some(*argument),
        })
        .collect::<Option<Vec<_>>>()?;
    let result = kserializer_of(checked);
    let parameter_types = arguments
        .iter()
        .map(|&argument| kserializer_of(argument))
        .collect::<Vec<_>>();
    let planned = match accessor(ctx, classifier, &parameter_types, result)? {
        Accessor::Selected(call) => PluginSynthesizedOperand::SingletonCall {
            call,
            arguments: arguments
                .iter()
                .map(|&argument| plan(ctx, argument))
                .collect::<Option<Vec<_>>>()?,
        },
        Accessor::Absent => match constructed_standard_serializer(classifier) {
            Some(serializer) if !arguments.is_empty() => operation(
                CONSTRUCTED,
                vec![serializer],
                Vec::new(),
                result,
                arguments
                    .iter()
                    .map(|&argument| plan(ctx, argument))
                    .collect::<Option<Vec<_>>>()?,
            ),
            _ => operation(GENERAL, Vec::new(), vec![checked], result, Vec::new()),
        },
    };
    Some(if ty.is_nullable() {
        operation(
            NULLABLE,
            Vec::new(),
            vec![checked],
            kserializer_of(ty),
            vec![planned],
        )
    } else {
        planned
    })
}

fn operation(
    operation: &'static str,
    data: Vec<TypeName>,
    types: Vec<Ty>,
    result: Ty,
    operands: Vec<PluginSynthesizedOperand>,
) -> PluginSynthesizedOperand {
    PluginSynthesizedOperand::Operation {
        plugin: "serialization",
        operation,
        data,
        types,
        result,
        operands,
    }
}

/// What a classifier's singleton offers the intrinsic's fast path.
enum Accessor {
    Absent,
    Selected(FrontendResolvedSingletonCall),
}

/// Ask the ordinary resolver/checker for the singleton call. The plugin only recognizes whether the
/// already-selected declaration is the serialization accessor contract; it never sees or chooses
/// another candidate.
fn accessor(
    ctx: &FrontendExpressionContext<'_>,
    classifier: TypeName,
    parameters: &[Ty],
    result: Ty,
) -> Option<Accessor> {
    let call = ctx.resolve_singleton_member_call(classifier, ACCESSOR_NAME, parameters, result);
    let Some(call) = call else {
        return Some(Accessor::Absent);
    };
    // Only a `@Serializable object` serves as its own accessor's receiver; any other classifier's
    // accessor lives on its companion.
    if (call.receiver == classifier
        && !ctx.has_classifier_annotation(classifier, type_name(SERIALIZABLE_FQ)))
        || call.selected.suspend
        || !is_serializer_accessor(&call, classifier, parameters.len())
    {
        return Some(Accessor::Absent);
    }
    Some(Accessor::Selected(call))
}

/// Whether `callable`'s DECLARED signature is exactly
/// `serializer(KSerializer<P1>, …, KSerializer<Pn>): KSerializer<classifier<P1, …, Pn>>`, the
/// `Pi` distinct type parameters in declaration order. A same-name, same-arity declaration whose
/// parameter or result type arguments differ is a different function and is never selected.
pub(super) fn is_serializer_accessor(
    call: &FrontendResolvedSingletonCall,
    classifier: TypeName,
    type_parameters: usize,
) -> bool {
    let callable = &call.selected.member;
    if callable.context_count != 0
        || callable.call_sig.vararg_index.is_some()
        || callable.call_sig.required != callable.params.len()
        || !call
            .argument_parameters
            .iter()
            .enumerate()
            .all(|(index, &parameter)| usize::try_from(parameter) == Ok(index))
    {
        return false;
    }
    let (params, ret) = callable
        .generic_sig
        .as_ref()
        .map_or((callable.params.as_slice(), callable.ret), |signature| {
            (signature.params.as_slice(), signature.ret)
        });
    signature_is_serializer_accessor(&callable.name, params, ret, classifier, type_parameters)
}

fn signature_is_serializer_accessor(
    name: &str,
    params: &[Ty],
    ret: Ty,
    classifier: TypeName,
    type_parameters: usize,
) -> bool {
    let serializer = type_name(KSERIALIZER_FQ);
    if name != ACCESSOR_NAME || params.len() != type_parameters {
        return false;
    }
    let mut formals: Vec<Ty> = Vec::with_capacity(type_parameters);
    for &parameter in params {
        let Some((owner, [argument])) = parameter.obj_parts() else {
            return false;
        };
        if owner != serializer
            || argument.is_nullable()
            || argument.ty_param_name().is_none()
            || formals.contains(argument)
        {
            return false;
        }
        formals.push(*argument);
    }
    let Some((owner, [served])) = ret.obj_parts() else {
        return false;
    };
    owner == serializer
        && !served.is_nullable()
        && served.kotlin_class_internal() == Some(classifier)
        && served.type_args() == formals.as_slice()
}

/// Realize one nested intrinsic-serializer operation. `true` when the kind belongs to this module;
/// an operation whose serializer cannot be built stays a placeholder, which fails closed.
pub(super) fn specialize(
    ir: &mut IrFile,
    ctx: &PluginContext,
    index: usize,
    kind: &str,
    exprs: &[ExprId],
    data: &[TypeName],
    types: &[Ty],
) -> bool {
    match (kind, exprs, data, types) {
        // A marker call of a library body the plugin planned no code for: the library's own
        // expansion, after the statements that run before it.
        (marker, [expansion, evaluated @ ..], [], [_])
            if MARKER_STUBS.iter().any(|stub| stub.marker == marker) =>
        {
            ir.exprs[index] = IrExpr::Block {
                stmts: evaluated.to_vec(),
                value: Some(*expansion),
            };
            true
        }
        (MODULE_RECEIVER, [receiver, serializer], [], []) => {
            // The receiver is evaluated for its effects and dropped; the serializer is the value.
            ir.exprs[index] = IrExpr::Block {
                stmts: vec![*receiver],
                value: Some(*serializer),
            };
            ir.set_physical_type(index as ExprId, super::class_ty(KSERIALIZER_FQ));
            true
        }
        (CONSTRUCTED, arguments, [serializer], []) => {
            // The intrinsic constructs the runtime serializer directly over its operands, without
            // narrowing them.
            let runtime = super::runtime_bindings::SerializationRuntime::of(ir);
            let constructed = super::runtime_bindings::SerializationRuntime::construct(
                ir,
                *serializer,
                runtime.standard_constructor(*serializer),
                arguments.to_vec(),
            );
            ir.exprs[index] = ir.exprs[constructed as usize].clone();
            move_declared_parameters(ir, constructed, index);
            ir.set_physical_type(index as ExprId, super::class_ty(KSERIALIZER_FQ));
            true
        }
        (NULLABLE, [inner], [], [serialized]) => {
            let wrapped = wrap_nullable_serializer(ir, *inner, *serialized);
            ir.exprs[index] = ir.exprs[wrapped as usize].clone();
            move_declared_parameters(ir, wrapped, index);
            true
        }
        (GENERAL, [], [], [ty]) => {
            if let Some(serializer) = super::element_serializer_expr(ir, ctx, ty) {
                ir.exprs[index] = ir.exprs[serializer as usize].clone();
                move_declared_parameters(ir, serializer, index);
                ir.set_physical_type(index as ExprId, super::class_ty(KSERIALIZER_FQ));
            }
            true
        }
        (MODULE_RECEIVER | CONSTRUCTED | NULLABLE | GENERAL, ..) => true,
        _ => false,
    }
}

/// An expression copied over `target` keeps the checked declared parameters of the call it copies.
fn move_declared_parameters(ir: &mut IrFile, source: ExprId, target: usize) {
    if let Some(declared) = ir.call_declared_params.get(&source).cloned() {
        ir.call_declared_params.insert(target as ExprId, declared);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serializer(argument: Ty) -> Ty {
        kserializer_of(argument)
    }

    #[test]
    fn the_accessor_is_selected_by_its_full_declared_signature() {
        let reading = type_name("dep/Reading");
        assert!(signature_is_serializer_accessor(
            ACCESSOR_NAME,
            &[],
            serializer(Ty::obj_name(reading)),
            reading,
            0
        ));
        let boxed = type_name("dep/Box");
        let t = Ty::ty_param("T0", Ty::nullable(Ty::obj("kotlin/Any")));
        assert!(signature_is_serializer_accessor(
            ACCESSOR_NAME,
            &[serializer(t)],
            serializer(Ty::obj_args_name(boxed, &[t])),
            boxed,
            1
        ));
    }

    /// The same name, arity and `KSerializer` outer types are not the accessor when a generic
    /// argument differs: a result serving another type, a concrete parameter argument, a result
    /// whose arguments are not the parameters, or a nullable served type.
    #[test]
    fn a_lookalike_overload_is_not_the_accessor() {
        let reading = type_name("dep/Reading");
        let boxed = type_name("dep/Box");
        let t = Ty::ty_param("T0", Ty::nullable(Ty::obj("kotlin/Any")));
        let u = Ty::ty_param("U0", Ty::nullable(Ty::obj("kotlin/Any")));
        for (params, ret, classifier, arity) in [
            (Vec::new(), serializer(Ty::String), reading, 0),
            (
                Vec::new(),
                serializer(Ty::nullable(Ty::obj_name(reading))),
                reading,
                0,
            ),
            (
                vec![serializer(Ty::String)],
                serializer(Ty::obj_args_name(boxed, &[Ty::String])),
                boxed,
                1,
            ),
            (
                vec![serializer(t)],
                serializer(Ty::obj_args_name(boxed, &[u])),
                boxed,
                1,
            ),
            (
                vec![serializer(t)],
                serializer(Ty::obj_args("kotlin/collections/List", &[t])),
                boxed,
                1,
            ),
        ] {
            assert!(
                !signature_is_serializer_accessor(ACCESSOR_NAME, &params, ret, classifier, arity,),
                "{params:?} -> {ret:?} must not be selected"
            );
        }
    }

    struct CompanionSerializerResolver {
        owner: TypeName,
        companion: TypeName,
        served: Ty,
    }

    impl crate::plugins::FrontendCallResolver for CompanionSerializerResolver {
        fn resolve_singleton_member_call(
            &self,
            classifier: TypeName,
            name: &str,
            arguments: &[Ty],
            expected_result: Ty,
        ) -> Option<FrontendResolvedSingletonCall> {
            if classifier != self.owner
                || name != ACCESSOR_NAME
                || !arguments.is_empty()
                || expected_result != serializer(self.served)
            {
                return None;
            }
            let member = crate::libraries::LibraryMember::new(
                ACCESSOR_NAME.to_owned(),
                Vec::new(),
                serializer(self.served),
                "()Lkotlinx/serialization/KSerializer;".to_owned(),
            );
            Some(FrontendResolvedSingletonCall {
                receiver: self.companion,
                selected: crate::plugins::FrontendSelectedMemberCall {
                    receiver: Ty::obj_name(self.companion),
                    member: Box::new(member),
                    ret: serializer(self.served),
                    suspend: false,
                },
                type_arguments: Vec::new(),
                type_argument_bounds: Vec::new(),
                argument_parameters: Vec::new(),
            })
        }
    }

    fn intrinsic_serializer_call(receiver: Option<Ty>, serialized: Ty) -> FrontendSelectedCall {
        intrinsic_serializer_call_with_owner(
            receiver,
            serialized,
            type_name("kotlinx/serialization/SerializersKt"),
            Some(type_name("kotlinx/serialization")),
        )
    }

    fn intrinsic_serializer_call_with_owner(
        receiver: Option<Ty>,
        serialized: Ty,
        owner: TypeName,
        top_level_package: Option<TypeName>,
    ) -> FrontendSelectedCall {
        let param = crate::types::TyParamName::new("T");
        let type_param = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        FrontendSelectedCall {
            expression: crate::ast::ExprId(10),
            explicit_receiver: receiver.map(|ty| (crate::ast::ExprId(9), ty)),
            implicit_receiver: None,
            owner,
            top_level_package,
            name: ACCESSOR_NAME.to_owned(),
            params: Vec::new(),
            ret: serializer(serialized),
            generic_sig: Some(crate::libraries::GenericSig {
                formals: vec![param],
                formal_bounds: vec![Vec::new()],
                receiver,
                params: Vec::new(),
                ret: serializer(type_param),
                return_policy: crate::libraries::GenericReturnPolicy::Exact,
            }),
            inline: crate::libraries::InlineKind::MustInline,
            implementation: None,
            type_arguments: vec![Some(serialized)],
            argument_slots: Vec::new(),
        }
    }

    #[test]
    fn free_intrinsic_serializer_call_prefers_companion_accessor() {
        let json_element = type_name("kotlinx/serialization/json/JsonElement");
        let companion = type_name("kotlinx/serialization/json/JsonElement$Companion");
        let resolver = CompanionSerializerResolver {
            owner: json_element,
            companion,
            served: Ty::obj_name(json_element),
        };
        let annotations = crate::plugins::ClassifierAnnotationMap::default();
        let ctx = FrontendExpressionContext {
            calls: Vec::new(),
            classifier_annotations: &annotations,
            call_resolver: Some(&resolver),
        };
        let call = intrinsic_serializer_call(None, Ty::obj_name(json_element));
        let Some(PluginExpressionPlan::Synthesized(PluginSynthesizedOperand::SingletonCall {
            call: resolved,
            arguments,
        })) = plan_call(&ctx, &call)
        else {
            panic!("expected synthesized companion call");
        };
        assert_eq!(resolved.receiver, companion);
        assert!(arguments.is_empty());
    }

    #[test]
    fn serializers_module_extension_serializer_call_is_not_intercepted() {
        let json_element = Ty::obj("kotlinx/serialization/json/JsonElement");
        let serializers_module = Ty::obj("kotlinx/serialization/modules/SerializersModule");
        let annotations = crate::plugins::ClassifierAnnotationMap::default();
        let ctx = FrontendExpressionContext {
            calls: Vec::new(),
            classifier_annotations: &annotations,
            call_resolver: None,
        };
        let call = intrinsic_serializer_call(Some(serializers_module), json_element);
        assert!(plan_call(&ctx, &call).is_none());
    }

    #[test]
    fn intrinsic_serializer_call_handles_builtins_nullables_and_constructed_standards() {
        let annotations = crate::plugins::ClassifierAnnotationMap::default();
        let ctx = FrontendExpressionContext {
            calls: Vec::new(),
            classifier_annotations: &annotations,
            call_resolver: None,
        };
        assert!(matches!(
            plan_call(&ctx, &intrinsic_serializer_call(None, Ty::Int)),
            Some(PluginExpressionPlan::Synthesized(
                PluginSynthesizedOperand::Operation {
                    operation: GENERAL,
                    ..
                }
            ))
        ));
        assert!(matches!(
            plan_call(
                &ctx,
                &intrinsic_serializer_call(None, Ty::nullable(Ty::Int))
            ),
            Some(PluginExpressionPlan::Synthesized(
                PluginSynthesizedOperand::Operation {
                    operation: NULLABLE,
                    ..
                }
            ))
        ));
        assert!(matches!(
            plan_call(
                &ctx,
                &intrinsic_serializer_call(
                    None,
                    Ty::obj_args("kotlin/collections/List", &[Ty::Int])
                )
            ),
            Some(PluginExpressionPlan::Synthesized(
                PluginSynthesizedOperand::Operation {
                    operation: CONSTRUCTED,
                    ..
                }
            ))
        ));
    }

    #[test]
    fn intrinsic_serializer_call_skips_plain_unserializable_classifier() {
        let annotations = crate::plugins::ClassifierAnnotationMap::default();
        let ctx = FrontendExpressionContext {
            calls: Vec::new(),
            classifier_annotations: &annotations,
            call_resolver: None,
        };
        let call = intrinsic_serializer_call(None, Ty::obj("demo/Plain"));
        assert!(plan_call(&ctx, &call).is_none());
    }

    #[test]
    fn klib_package_owned_intrinsic_call_plans_like_jvm_facade_call_and_member_call_does_not() {
        let json_element = type_name("kotlinx/serialization/json/JsonElement");
        let companion = type_name("kotlinx/serialization/json/JsonElement$Companion");
        let resolver = CompanionSerializerResolver {
            owner: json_element,
            companion,
            served: Ty::obj_name(json_element),
        };
        let annotations = crate::plugins::ClassifierAnnotationMap::default();
        let ctx = FrontendExpressionContext {
            calls: Vec::new(),
            classifier_annotations: &annotations,
            call_resolver: Some(&resolver),
        };
        let jvm_call = intrinsic_serializer_call_with_owner(
            None,
            Ty::obj_name(json_element),
            type_name("kotlinx/serialization/SerializersKt"),
            Some(type_name("kotlinx/serialization")),
        );
        let klib_call = intrinsic_serializer_call_with_owner(
            None,
            Ty::obj_name(json_element),
            type_name("kotlinx/serialization"),
            Some(type_name("kotlinx/serialization")),
        );
        let member_call = intrinsic_serializer_call_with_owner(
            None,
            Ty::obj_name(json_element),
            type_name("kotlinx/serialization/SomeClass"),
            None,
        );
        let Some(PluginExpressionPlan::Synthesized(PluginSynthesizedOperand::SingletonCall {
            call: klib_resolved,
            arguments: klib_arguments,
        })) = plan_call(&ctx, &klib_call)
        else {
            panic!("expected synthesized companion call for KLIB package-owned call");
        };
        let Some(PluginExpressionPlan::Synthesized(PluginSynthesizedOperand::SingletonCall {
            call: jvm_resolved,
            arguments: jvm_arguments,
        })) = plan_call(&ctx, &jvm_call)
        else {
            panic!("expected synthesized companion call for JVM facade-owned call");
        };
        assert_eq!(klib_resolved.receiver, jvm_resolved.receiver);
        assert_eq!(klib_resolved.receiver, companion);
        assert_eq!(
            klib_resolved.selected.member.name,
            jvm_resolved.selected.member.name
        );
        assert!(klib_arguments.is_empty());
        assert!(jvm_arguments.is_empty());
        assert!(plan_call(&ctx, &member_call).is_none());
    }
}

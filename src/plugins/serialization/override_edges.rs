//! The override edges a generated `$serializer` publishes for the library interface members its
//! generated members implement, so a target that dispatches through interface records finds an
//! implementation of `KSerializer.descriptor`, `serialize`, `deserialize` and the
//! `GeneratedSerializer` members, as it does for a class that declares them in source.

use super::generated_members::GeneratedSerializerMembers;
use super::runtime_bindings::{
    SerializationRuntime, DESERIALIZATION_STRATEGY, GENERATED_SERIALIZER, KSERIALIZER,
    SERIALIZATION_STRATEGY,
};
use crate::ir::{IrFile, IrFunctionOverride, IrPropertyOverride};
use crate::types::{Ty, TypeName};

/// Publish the edges of `serializer`'s generated members, which implement the library members the
/// file's runtime bindings selected.
pub(super) fn publish(
    ir: &mut IrFile,
    serializer: TypeName,
    serialized: Ty,
    members: GeneratedSerializerMembers,
    runtime: &SerializationRuntime,
) {
    let encoder = Ty::obj(super::runtime_bindings::ENCODER);
    let decoder = Ty::obj(super::runtime_bindings::DECODER);
    let function_edge =
        |overridden: &crate::plugins::runtime_declarations::BoundRuntimeFunction,
         owner: &str,
         name: &str,
         implementation: u32,
         applied: (Vec<Ty>, Ty)| {
            let target = overridden.target;
            let declared = (overridden.params.clone(), overridden.ret);
            IrFunctionOverride {
                implementation: crate::ir::ResolvedFunctionOverrideTarget::External(target),
                implementation_function: Some(implementation),
                implementation_owner: serializer,
                overridden: crate::ir::ResolvedFunctionOverrideTarget::External(target),
                overridden_owner: crate::types::type_name(owner),
                overridden_semantic_role: None,
                collection_barrier: None,
                overridden_is_interface: true,
                name: name.to_owned(),
                overridden_parameter_identities: (0..declared.0.len() as u32)
                    .map(|ordinal| crate::ir::ResolvedParameterIdentity::Unnamed { ordinal })
                    .collect(),
                implementation_parameter_identities: Vec::new(),
                declared_parameters: declared.0,
                declared_result: declared.1,
                implementation_parameters: applied.0.clone(),
                implementation_result: applied.1,
                applied_parameters: applied.0,
                applied_result: applied.1,
                suspend: false,
                has_kotlin_superclass_override: false,
                depth: 0,
            }
        };
    let strings = Ty::obj_args(
        "kotlin/Array",
        &[Ty::obj_args(
            KSERIALIZER,
            &[Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")))],
        )],
    );
    let edges = vec![
        function_edge(
            &runtime.strategy_serialize,
            SERIALIZATION_STRATEGY,
            "serialize",
            members.serialize,
            (vec![encoder, serialized], Ty::Unit),
        ),
        function_edge(
            &runtime.strategy_deserialize,
            DESERIALIZATION_STRATEGY,
            "deserialize",
            members.deserialize,
            (vec![decoder], serialized),
        ),
        function_edge(
            &runtime.child_serializers,
            GENERATED_SERIALIZER,
            "childSerializers",
            members.child_serializers,
            (Vec::new(), strings),
        ),
        function_edge(
            &runtime.type_parameters_serializers,
            GENERATED_SERIALIZER,
            "typeParametersSerializers",
            members.type_parameter_serializers,
            (Vec::new(), strings),
        ),
    ];
    ir.function_overrides
        .entry(serializer)
        .or_default()
        .extend(edges);
    // `KSerializer.descriptor` overrides the descriptor of both strategies, so a call through
    // either interface reaches the generated getter as one through `KSerializer` does.
    for (overridden, owner) in [
        (&runtime.serializer_descriptor, KSERIALIZER),
        (
            &runtime.serialization_strategy_descriptor,
            SERIALIZATION_STRATEGY,
        ),
        (
            &runtime.deserialization_strategy_descriptor,
            DESERIALIZATION_STRATEGY,
        ),
    ] {
        let descriptor_ty = overridden.ret;
        ir.property_overrides
            .entry(serializer)
            .or_default()
            .push(IrPropertyOverride {
                // One generated getter realizes one property declaration, the one it implements
                // from `KSerializer`; the edges differ in the declaration each one overrides.
                implementation: (crate::ir::ResolvedPropertyOverrideTarget::External(
                    runtime.serializer_descriptor.target,
                ))
                .into(),
                implementation_getter: Some(members.descriptor),
                implementation_setter: None,
                implementation_owner: serializer,
                overridden: crate::ir::ResolvedPropertyOverrideTarget::External(overridden.target),
                overridden_owner: crate::types::type_name(owner),
                overridden_is_interface: true,
                name: "descriptor".to_owned(),
                declared_type: descriptor_ty,
                applied_type: descriptor_ty,
                implementation_type: descriptor_ty,
                declared_receiver: None,
                implementation_receiver: None,
                declared_contexts: Vec::new(),
                implementation_contexts: Vec::new(),
                declared_context_identities: Vec::new(),
                overridden_setter_value: None,
                implementation_mutable: false,
                has_kotlin_superclass_override: false,
                depth: 0,
            });
    }
}

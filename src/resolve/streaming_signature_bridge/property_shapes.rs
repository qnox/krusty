use crate::fir::{
    DeclarationFlags, DeclarationId, DeclarationKind, ResolvedModuleIndex, ResolvedTy,
    StreamedHeaderModule,
};
use crate::fx_hash::HashMap;
use crate::types::ContextParameterKind;

pub(super) fn publish_source_property_shapes(
    headers: &StreamedHeaderModule,
    index: &mut ResolvedModuleIndex,
    resolved_receivers: &HashMap<DeclarationId, ResolvedTy>,
    backing_field_types: &HashMap<DeclarationId, ResolvedTy>,
) {
    for stub in headers.stubs.iter().filter(|stub| {
        stub.kind == DeclarationKind::Property
            && !stub.flags.has(DeclarationFlags::COMPILER_GENERATED)
    }) {
        if index.signature(stub.id).is_none() {
            continue;
        }
        let declaration = headers.syntax.declaration(stub.id).expect("compact header");
        let crate::fir::HeaderDeclarationKind::Property {
            context_parameters,
            mutable,
            setter_parameter_name,
            ..
        } = declaration.kind
        else {
            unreachable!("a property stub must own a property header")
        };
        let property = crate::fir::PropertyId::from_raw(stub.id.raw());
        let context_parameters = headers.syntax.parameters(context_parameters);
        index.publish_property_shape(
            property,
            stub.id,
            u32::try_from(context_parameters.len()).expect("too many property context parameters"),
            u32::try_from(
                context_parameters
                    .iter()
                    .filter(|parameter| parameter.context_kind == ContextParameterKind::Named)
                    .count(),
            )
            .expect("too many named property context parameters"),
            resolved_receivers.get(&stub.id).copied(),
            mutable,
        );
        let names = &headers.lookup_names;
        index.publish_property_parameter_identities(
            property,
            context_parameters.iter().map(|parameter| {
                (
                    names.get(parameter.name).expect("parameter spelling"),
                    parameter.context_kind,
                )
            }),
            setter_parameter_name.and_then(|name| headers.lookup_names.get(name)),
        );
        if let Some(storage) = backing_field_types.get(&stub.id).copied() {
            index.publish_property_storage_type(property, storage);
        }
    }
}

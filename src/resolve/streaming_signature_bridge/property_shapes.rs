use crate::fir::{
    DeclarationFlags, DeclarationId, DeclarationKind, ResolvedModuleIndex, ResolvedTy,
    StreamedHeaderModule,
};
use crate::fx_hash::HashMap;
use crate::types::ContextParameterKind as ContextKind;

pub(super) fn publish(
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
        let parameters = headers.syntax.parameters(context_parameters);
        let named = parameters
            .iter()
            .filter(|parameter| parameter.context_kind == ContextKind::Named)
            .count();
        index.publish_property_shape(
            property,
            stub.id,
            u32::try_from(parameters.len()).expect("too many property context parameters"),
            u32::try_from(named).expect("too many named property context parameters"),
            resolved_receivers.get(&stub.id).copied(),
            mutable,
        );
        let names = &headers.lookup_names;
        index.publish_property_parameter_identities(
            property,
            parameters.iter().map(|parameter| {
                (
                    names.get(parameter.name).expect("parameter spelling"),
                    parameter.context_kind,
                )
            }),
            setter_parameter_name.and_then(|name| names.get(name)),
        );
        if let Some(storage) = backing_field_types.get(&stub.id).copied() {
            index.publish_property_storage_type(property, storage);
        }
    }
}

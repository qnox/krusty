//! Source property identities published from finalized signatures.
//!
//! One loop owns this. Signature finalization calls it where source property shapes are due, and
//! on any earlier return, so a `const val` whose signature already finalized still has the identity
//! its folded payload is stored on.

use crate::fir::{
    DeclarationId, DeclarationKind, ResolvedModuleIndex, ResolvedTy, StreamedHeaderModule,
};
use crate::fx_hash::HashMap;

pub(super) fn publish_source_property_shapes(
    headers: &StreamedHeaderModule,
    index: &mut ResolvedModuleIndex,
    resolved_receivers: &HashMap<DeclarationId, ResolvedTy>,
    backing_field_types: &HashMap<DeclarationId, ResolvedTy>,
) {
    for stub in headers.stubs.iter().filter(|stub| {
        stub.kind == DeclarationKind::Property
            && !stub
                .flags
                .has(crate::fir::DeclarationFlags::COMPILER_GENERATED)
    }) {
        if index.signature(stub.id).is_none() {
            continue;
        }
        let declaration = headers
            .syntax
            .declaration(stub.id)
            .expect("a property stub must retain its compact header");
        let crate::fir::HeaderDeclarationKind::Property {
            receiver: _,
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
                    .filter(|parameter| {
                        parameter.context_kind == crate::types::ContextParameterKind::Named
                    })
                    .count(),
            )
            .expect("too many named property context parameters"),
            resolved_receivers.get(&stub.id).copied(),
            mutable,
        );
        index.publish_property_parameter_identities(
            property,
            context_parameters.iter().map(|parameter| {
                (
                    headers
                        .lookup_names
                        .get(parameter.name)
                        .expect("a property context parameter retains its source spelling"),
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

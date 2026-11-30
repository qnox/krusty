//! Capture storage synthesized for a retained inline or anonymous body.
//!
//! An unpublishable capture belongs to a type the frontend already rejected. Recording that
//! failure and continuing leaves the callable headers solved before it, including an enum entry's
//! method and the enum's constructor.

use crate::fir::{DeclarationFlags, DeclarationId, DeclarationKind};
use crate::fx_hash::HashMap;
use crate::types::TypeName;

use super::stable_property_index::StableMemberIndex;
use super::{ProductionSignatureSemantics, SymbolTable};

pub(super) fn publish(
    index: &mut crate::fir::ResolvedModuleIndex,
    headers: &crate::fir::StreamedHeaderModule,
    table: &SymbolTable,
    classifier_types: &HashMap<DeclarationId, TypeName>,
    stable_members: &StableMemberIndex,
    semantics: &ProductionSignatureSemantics<'_>,
    failed: &mut Vec<DeclarationId>,
) {
    for stub in headers.stubs.iter().filter(|stub| {
        stub.kind == DeclarationKind::Property
            && stub.flags.has(DeclarationFlags::COMPILER_GENERATED)
    }) {
        // A capture a builder lambda recorded before its call was solved takes that solution.
        let Some((parameters, result, receiver)) = stable_members.property(stub.id) else {
            failed.push(stub.id);
            continue;
        };
        let Some(result) = semantics.complete_postponed_variables(result) else {
            failed.push(stub.id);
            continue;
        };
        if receiver.is_some()
            || !parameters.is_empty()
            || index
                .publish_signature(stub.id, parameters, result)
                .is_err()
        {
            failed.push(stub.id);
            continue;
        }
        let mutable = headers
            .declarations
            .anchor(stub.id)
            .and_then(|anchor| anchor.owner)
            .and_then(|owner| classifier_types.get(&owner))
            .and_then(|classifier| {
                table
                    .anonymous_object_types
                    .iter()
                    .find_map(|(source, candidate)| {
                        (*candidate == *classifier && source.0 == stub.source.raw())
                            .then_some(source)
                    })
            })
            .and_then(|source| table.anonymous_object_captures.get(source))
            .and_then(|captures| {
                let name = stub
                    .lookup_name
                    .and_then(|name| headers.lookup_names.get(name))?;
                captures
                    .iter()
                    .find(|capture| capture.name == name)
                    .map(|capture| capture.shared_cell)
            })
            .unwrap_or(false);
        let property = crate::fir::PropertyId::from_raw(stub.id.raw());
        index.publish_property_shape(property, stub.id, 0, 0, None, mutable);
        index.publish_property_source_hidden(property);
        index.publish_property_parameter_identities(property, std::iter::empty(), None);
    }
}

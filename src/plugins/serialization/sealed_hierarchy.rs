//! The classifiers of a sealed hierarchy that another file of the module declares.
//!
//! A sealed base's `SealedClassSerializer` names every concrete subclass the hierarchy reaches, so a
//! plugin that sees one file reads the rest of the hierarchy from the classifier facts.

use super::SERIALIZABLE_FQ;
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::IrFile;
use crate::types::{type_name, ClassifierDeclarationKind, SubclassShape, Ty, TypeName};

/// One classifier of a sealed hierarchy, declared apart from the file being compiled.
#[derive(Clone, Debug)]
pub(crate) struct ExternalSealedMember {
    pub(super) shape: SubclassShape,
    /// A generic final class whose serializer the plugin generated: the hierarchy's serializer
    /// constructs that `$serializer` over one serializer per type parameter.
    pub(super) generic_generated: bool,
}

pub(crate) type ExternalSealedMembers = HashMap<TypeName, ExternalSealedMember>;

/// Every classifier below a sealed class or interface of `ir` that `ir` does not declare.
pub(crate) fn external_sealed_members(
    ir: &IrFile,
    classifiers: &dyn crate::types::ClassifierFactSource,
) -> ExternalSealedMembers {
    let declared: HashSet<TypeName> = ir.classes.iter().map(|class| class.fq_name_id()).collect();
    let mut pending: Vec<TypeName> = ir
        .classes
        .iter()
        .filter(|class| class.is_sealed)
        .flat_map(|class| class.sealed_subclasses.iter_ids())
        .collect();
    let mut members = ExternalSealedMembers::default();
    while let Some(classifier) = pending.pop() {
        // A sealed class this file declares is a root of the walk already.
        if declared.contains(&classifier) || members.contains_key(&classifier) {
            continue;
        }
        let Some(declaration) = classifiers.classifier_declaration(classifier) else {
            continue;
        };
        let Some(shape) = declaration.subclass_shape else {
            continue;
        };
        pending.extend(shape.sealed_subclasses.iter().flatten());
        let generic_generated = declaration.kind == ClassifierDeclarationKind::Class
            && !declaration.is_abstract
            && !shape.type_parameters.is_empty()
            && classifiers
                .classifier_annotations(classifier)
                .is_some_and(|annotations| {
                    annotations.iter().any(|application| {
                        application.annotation == type_name(SERIALIZABLE_FQ)
                            && application.arguments.iter().all(|(name, _)| name != "with")
                    })
                });
        members.insert(
            classifier,
            ExternalSealedMember {
                shape: *shape,
                generic_generated,
            },
        );
    }
    members
}

/// The classifiers the hierarchies' serializers need an element serializer for: the concrete
/// members, in a stable order, but for those constructed from their generated classes.
pub(crate) fn sealed_element_types(members: &ExternalSealedMembers) -> Vec<Ty> {
    let mut concrete: Vec<TypeName> = members
        .iter()
        .filter(|(_, member)| member.shape.sealed_subclasses.is_none() && !member.generic_generated)
        .map(|(&classifier, _)| classifier)
        .collect();
    concrete.sort_by(|a, b| a.fq_name_cmp(*b));
    concrete.into_iter().map(Ty::obj_name).collect()
}

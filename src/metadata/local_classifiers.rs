//! Classifiers declared in executable code, and those nested in them. Their metadata records give
//! them LOCAL visibility and local class ids; JVM emission also writes them no nullability
//! annotations.

use crate::fx_hash::{HashMap, HashSet};

use crate::ir::{IrClass, IrFile};
use crate::types::TypeName;

/// kotlinc's `IrClass.isLocal` for a declared classifier: a class declared in executable code (a
/// local class or an anonymous object) or nested, at any depth, in one. An enum entry's body is an
/// anonymous object too, so what it nests is local, although the body itself keeps an ordinary
/// member's nullability annotations. kotlinc's lambda and callable-reference classes are local
/// too, so generated classes nested in them (such as their continuations) inherit local status.
pub fn is_local(ir: &IrFile, class: &IrClass) -> bool {
    is_local_in(ir, class, &|owner| ir.class_id_by_name(owner))
}

/// [`is_local`], finding each declared owner through `class_id`, which must answer as
/// [`IrFile::class_id_by_name`] does.
pub(super) fn is_local_in(
    ir: &IrFile,
    class: &IrClass,
    class_id: &dyn Fn(TypeName) -> Option<crate::ir::ClassId>,
) -> bool {
    class.is_local_class
        || class.is_anonymous_object
        || class.func_ref.is_some()
        || class.prop_ref.is_some()
        || class.lambda.is_some()
        || class
            .fq_name_id()
            .existing_nested_owners()
            .into_iter()
            .find_map(class_id)
            .is_some_and(|owner| {
                let owner = &ir.classes[owner as usize];
                owner.is_enum_entry || is_local_in(ir, owner, class_id)
            })
}

/// The semantic identities of every type parameter `class`'s enclosing classes declare, outermost
/// class first.
pub(crate) fn enclosing_type_parameters(ir: &IrFile, class: &IrClass) -> Vec<String> {
    let mut owners = class.fq_name_id().existing_nested_owners();
    owners.reverse();
    owners
        .into_iter()
        .filter_map(|owner| ir.class_signature_name(owner))
        .flat_map(|signature| &signature.type_params)
        .map(|parameter| parameter.semantic_name.clone())
        .collect()
}

/// Every classifier of the file whose `@Metadata` class id is local: those for which [`is_local`]
/// holds, and enum entry bodies.
///
/// Each class's metadata asks for this set, so its owner lookups go through one index of the file's
/// classes rather than a scan of them per lookup. Locality starts at a local class, an anonymous
/// object or an enum entry body: a file declaring none of them has no local class id, and its
/// classes' owners need no lookup at all.
pub fn names(ir: &IrFile) -> HashSet<TypeName> {
    let Some(class_ids) = potential_local_owners(ir) else {
        return HashSet::default();
    };
    let class_id = |owner: TypeName| class_ids.get(&owner).copied();
    ir.classes
        .iter()
        .filter(|class| class.is_enum_entry || is_local_in(ir, class, &class_id))
        .map(|class| class.fq_name_id())
        .collect()
}

/// The first class of each name, when the file contains any declaration that can make a child local.
pub(super) fn potential_local_owners(ir: &IrFile) -> Option<HashMap<TypeName, crate::ir::ClassId>> {
    if !ir.classes.iter().any(|class| {
        class.is_local_class
            || class.is_anonymous_object
            || class.is_enum_entry
            || class.func_ref.is_some()
            || class.prop_ref.is_some()
            || class.lambda.is_some()
    }) {
        return None;
    }
    let mut class_ids = HashMap::with_capacity_and_hasher(ir.classes.len(), Default::default());
    for (id, class) in ir.classes.iter().enumerate() {
        // `class_id_by_name` answers with the first class of a name.
        class_ids
            .entry(class.fq_name)
            .or_insert(crate::ir::ClassId::try_from(id).expect("too many classes for a class id"));
    }
    Some(class_ids)
}

/// Anonymous declarations use their raw class ID even inside an enum entry's namespace.
/// Enum-entry bodies have a distinct declaration role and keep their member class IDs.
pub fn is_anonymous(class: &IrClass) -> bool {
    class.is_anonymous_object && !class.is_enum_entry
}

pub fn anonymous_names(ir: &IrFile) -> HashSet<TypeName> {
    ir.classes
        .iter()
        .filter(|class| is_anonymous(class))
        .map(|class| class.fq_name_id())
        .collect()
}

/// Classifiers in an enum entry body's declaration namespace. Members and class-initializer
/// objects keep that namespace; a class declared in an executable body starts a raw local ID.
/// Follow the retained declaration context, since generated naming segments need not be classes.
pub fn enum_entry_bodies(ir: &IrFile) -> HashSet<TypeName> {
    let mut namespaces: HashSet<_> = ir
        .classes
        .iter()
        .filter(|class| class.is_enum_entry)
        .map(|class| class.fq_name_id())
        .collect();
    let mut children: HashMap<TypeName, Vec<TypeName>> = HashMap::default();
    for (class_id, class) in ir.classes.iter().enumerate() {
        let owner = match (class.declaration_context, &class.declaration_name) {
            (Some(crate::ir::IrClassDeclarationContext::ClassInitializer { owner }), _) => {
                Some(owner)
            }
            (
                Some(crate::ir::IrClassDeclarationContext::Member),
                Some(crate::types::ClassifierDeclarationName::Nested { owner, .. }),
            ) => Some(*owner),
            (Some(crate::ir::IrClassDeclarationContext::Member), None) => ir
                .local_class_name_provenance
                .get(&(class_id as crate::ir::ClassId))
                .and_then(|provenance| match provenance.lexical_owner {
                    Some(crate::ir::IrLocalClassOwner::Class(owner)) => {
                        Some(ir.classes[owner as usize].fq_name_id())
                    }
                    Some(crate::ir::IrLocalClassOwner::External(owner)) => Some(owner),
                    None => None,
                }),
            _ => None,
        };
        if let Some(owner) = owner {
            children.entry(owner).or_default().push(class.fq_name_id());
        }
    }
    let mut pending: Vec<_> = namespaces.iter().copied().collect();
    while let Some(owner) = pending.pop() {
        for &child in children.get(&owner).into_iter().flatten() {
            if namespaces.insert(child) {
                pending.push(child);
            }
        }
    }
    namespaces
}

#[cfg(test)]
mod tests;

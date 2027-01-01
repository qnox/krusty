//! Which classes of a file another file of the module, or a later consumer of its KLIB, extends.

use krusty::ir::IrFile;

use super::Unsupported;

/// The classes of `ir` another file of the module extends, with their superclasses in this file:
/// what a later file's subclass names by symbol, so their objects define those symbols for the
/// link to find. Of a support unit's classes, the dependency classes the module plan numbers are
/// the ones a source file extends: through a named class, or through the local class of an inline
/// template a call expands there.
pub(in crate::codegen) fn extended_elsewhere(
    ir: &IrFile,
    unit_kind: krusty::backend::CheckedIrUnitKind,
    module_facts: &krusty::backend::BackendModuleFacts,
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    signatures: &krusty::backend::DependencyExportSignatures,
) -> Result<krusty::fx_hash::HashSet<krusty::ir::ClassId>, Unsupported> {
    let mut extended = krusty::fx_hash::HashSet::default();
    let classes = module_facts.classes();
    let support = unit_kind != krusty::backend::CheckedIrUnitKind::Source;
    for (id, class) in ir.classes.iter().enumerate() {
        if class.is_interface
            || class.ownership == krusty::ir::ClassOwnership::EarlierUnit
            || krusty::backend::is_declared_in_executable_code(ir, id as u32)
        {
            continue;
        }
        // A local class of a later file, which no header names, may extend any class open to
        // extension, so every such class is laid out for one.
        if (class.is_open || class.is_abstract)
            && !class.is_local_class
            && !class.is_anonymous_object
        {
            extended.insert(id as krusty::ir::ClassId);
        }
        if support && !classes.is_dependency_class(class.fq_name) {
            continue;
        }
        if classes
            .subclasses_of(class.fq_name)
            .any(|subclass| ir.class_id_by_name(subclass).is_none())
            || (support && classes.is_inline_template_superclass(class.fq_name))
        {
            extended.insert(id as krusty::ir::ClassId);
        }
        // A public open source classifier can be subclassed by a later KLIB consumer. Its
        // physical layout and constructor/activation entries therefore need a provider-owned
        // linkable record even when this source module has no local subclass.
        let source_identity = match classifiers
            .classifier(class.fq_name)
            .filter(|fact| !support && fact.source && fact.is_extensible)
        {
            Some(fact) => crate::laid_out_classes::producer_class_identity(
                unit_kind,
                signatures.classifier(id as krusty::ir::ClassId),
                fact.klib_identity.as_ref(),
            )?,
            None => None,
        };
        if source_identity.is_some() {
            extended.insert(id as krusty::ir::ClassId);
        }
    }
    Ok(extended)
}

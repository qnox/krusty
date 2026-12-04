//! Serialization context for the checked dependency arena.

use crate::backend::{CheckedDependencyInlineBodies, DependencyExportSignatures};
use crate::fx_hash::HashSet;
use crate::ir::{emitted_declaration_roots, EmittedDeclaration, ExprId, IrClass, IrFile};

use super::inline_ir::DeclarationSignatures;

/// Start with signed source functions, their declared defaults, and the constructor and storage
/// bodies the KLIB declares. Lowering may have left other functions and expressions in the IR.
pub(super) fn serialized_roots(
    ir: &IrFile,
    classes: &[&IrClass],
    declarations: &DeclarationSignatures,
) -> Vec<ExprId> {
    let class_ids = classes
        .iter()
        .filter_map(|class| ir.class_id_by_name(class.fq_name))
        .collect::<HashSet<_>>();
    let mut roots = emitted_declaration_roots(ir)
        .into_iter()
        .filter_map(|entry| match entry.declaration {
            EmittedDeclaration::PrimaryConstructor(class)
            | EmittedDeclaration::SecondaryConstructor { class, .. }
                if class_ids.contains(&class) =>
            {
                Some(entry.root)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut functions = declarations.functions().collect::<Vec<_>>();
    functions.sort_unstable();
    for function in functions {
        roots.extend(
            ir.functions
                .get(function as usize)
                .and_then(|function| function.body),
        );
        if let Some(defaults) = ir.declared_param_defaults(function) {
            roots.extend(defaults.iter().flatten().copied());
        }
    }
    for class in classes.iter().filter(|class| !class.is_interface) {
        if let Some(defaults) = ir.class_ctor_defaults_name(class.fq_name) {
            roots.extend(defaults.iter().flatten().copied());
        }
        for constructor in &class.secondary_ctors {
            roots.extend(constructor.defaults.iter().flatten().copied());
        }
    }
    roots.extend(
        ir.package_properties.iter().filter_map(|property| {
            super::property_ir::package_property_storage(ir, property)?.init
        }),
    );
    roots
}

pub(super) struct DependencyInlineBodies<'a> {
    pub(super) checked: &'a CheckedDependencyInlineBodies,
    pub(super) declarations: DeclarationSignatures,
    pub(super) exports: DependencyExportSignatures,
}

impl<'a> DependencyInlineBodies<'a> {
    pub(super) fn new(checked: &'a CheckedDependencyInlineBodies) -> Self {
        Self {
            checked,
            declarations: DeclarationSignatures::default(),
            exports: DependencyExportSignatures::default(),
        }
    }
}

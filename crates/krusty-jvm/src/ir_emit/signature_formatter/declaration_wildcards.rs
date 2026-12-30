//! `@JvmSuppressWildcards` on the declaration a signature belongs to.
//!
//! The annotation of the declaration itself wins over the ones of the declarations containing it.
//! `true` writes no declaration-site wildcard at any depth; `false` writes every one, redundant or
//! not. A property's annotation reaches its backing field only: its accessors read the containing
//! declarations. Supertypes and type-parameter bounds keep their own mode.

use super::{JvmSignatureFormatter, Wildcards};
use crate::ir_emit::field_visibility;
use krusty::ir::{
    DeclarationAnnotations, IrClass, IrConst, IrEnclosure, IrFile, IrLocalPropertyLayout,
};
use krusty::types::Ty;

const JVM_SUPPRESS_WILDCARDS: &str = "kotlin/jvm/JvmSuppressWildcards";

/// The `suppress` argument of the annotation on one declaration, if it carries it.
fn written(annotations: &DeclarationAnnotations) -> Option<bool> {
    let application = annotations
        .applications()
        .find(|application| application.internal.matches(JVM_SUPPRESS_WILDCARDS))?;
    let suppress = application
        .values
        .iter()
        .find(|(element, _)| element == "suppress")
        .and_then(|(_, value)| match value {
            krusty::ir::AnnoValue::Const(IrConst::Boolean(suppress)) => Some(*suppress),
            _ => None,
        });
    Some(suppress.unwrap_or(true))
}

/// The setting a class's members inherit: its own, else the containing declaration's.
fn class_setting(ir: &IrFile, class: &IrClass) -> Option<bool> {
    if let Some(setting) = written(&class.applied_annotations) {
        return Some(setting);
    }
    match class.enclosure {
        Some(IrEnclosure::Function(function) | IrEnclosure::DefaultFunction(function)) => {
            function_setting(ir, function)
        }
        _ => {
            let outer = class.fq_name.nested_owner()?;
            let outer = ir.classes.iter().find(|class| class.fq_name == outer)?;
            class_setting(ir, outer)
        }
    }
}

fn function_setting(ir: &IrFile, function: u32) -> Option<bool> {
    if let Some(setting) = ir.function_annotations.get(&function).and_then(written) {
        return Some(setting);
    }
    let owner = ir.functions.get(function as usize)?.dispatch_receiver?;
    let owner = ir.classes.iter().find(|class| class.fq_name == owner)?;
    class_setting(ir, owner)
}

impl<'a> JvmSignatureFormatter<'a> {
    fn declared(&self, suppress: Option<bool>) -> Self {
        Self {
            ir: self.ir,
            symbols: self.symbols,
            run: self.run,
            suppress,
        }
    }

    /// This formatter for a method's signature.
    pub(in crate::ir_emit) fn for_function(&self, function: u32) -> Self {
        self.declared(function_setting(self.ir, function))
    }

    /// This formatter for a constructor's or a synthesized accessor's signature.
    pub(in crate::ir_emit) fn for_class(&self, class: &IrClass) -> Self {
        self.declared(class_setting(self.ir, class))
    }

    /// This formatter for the backing field of `class`'s property `name`.
    pub(in crate::ir_emit) fn for_field(&self, class: &IrClass, name: &str) -> Self {
        let own = class
            .property_annotations
            .iter()
            .filter(|property| property.property == name)
            .map(|property| &property.annotations)
            .chain(
                class
                    .field_annotations
                    .iter()
                    .filter(|field| field.field == name)
                    .map(|field| &field.annotations),
            )
            .find_map(written);
        self.declared(own.or_else(|| class_setting(self.ir, class)))
    }

    /// The `Signature` of the instance field `index` of `class`, under the setting of the property
    /// it backs.
    pub(in crate::ir_emit) fn backing_field_signature(
        &self,
        class: &IrClass,
        index: usize,
        ty: &Ty,
        type_parameter: Option<&str>,
    ) -> Option<String> {
        self.for_field(class, &class.fields[index].name)
            .field_signature(
                ty,
                type_parameter,
                field_visibility::backs_var_property(class, index),
            )
    }

    /// This formatter for the static field `index`, a property of a class or of the file.
    pub(in crate::ir_emit) fn for_static(&self, index: u32) -> Self {
        if let Some((companion, property)) = self.ir.hoisted_companion_property(index) {
            return self.for_field(companion, &property.name);
        }
        let top_level = self
            .ir
            .local_property_layouts
            .iter()
            .find_map(|(property, layout)| {
                matches!(
                    layout,
                    IrLocalPropertyLayout::TopLevelStorage { storage, .. } if *storage == index
                )
                .then(|| self.ir.package_property_annotations.get(property))
                .flatten()
            });
        match top_level {
            Some(annotations) => self
                .declared(written(&annotations.property).or_else(|| written(&annotations.field))),
            None => self.declared(
                self.ir
                    .statics
                    .get(index as usize)
                    .and_then(|field| field.owner)
                    .and_then(|owner| self.ir.classes.iter().find(|class| class.fq_name == owner))
                    .and_then(|owner| class_setting(self.ir, owner)),
            ),
        }
    }

    /// The mode a position of this declaration is written in.
    pub(super) fn position(&self, wildcards: Wildcards) -> Wildcards {
        match (self.suppress, wildcards) {
            (_, Wildcards::Supertype | Wildcards::Generic) | (None, _) => wildcards,
            (Some(true), _) => Wildcards::Omitted,
            (Some(false), _) => Wildcards::Generic,
        }
    }
}

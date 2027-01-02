//! Templates of inline dependency functions, lowered from their serialized KLIB bodies.
//!
//! The semantic provider supplies each selected callable's record (its source name, parameters,
//! type parameters and inline modifiers) and the serialized bodies of the KLIBs it loaded. Common
//! lowering asks for a template by the opaque identity a checked call selected, and the body is
//! lowered into the calling file by the target-free KLIB body lowering.

use std::sync::Arc;

use crate::fir::ExternalCallableId;
use crate::fir_lower::{DependencyInlineTemplate, DependencyInlineTemplates};
use crate::ir::IrFile;
use crate::klib_lowering::{lower_inline_template, TemplateCallees};
use crate::libraries::SemanticPlatform;
use crate::plugins::PluginHost;

/// Templates lowered from the serialized bodies of the platform's KLIB dependencies.
pub(super) struct KlibInlineTemplates {
    platform: Arc<dyn SemanticPlatform>,
    /// The compilation's plugins, which replace the calls of the declarations they own before
    /// any inline call is expanded.
    plugins: PluginHost,
    /// Whether every inline call is expanded, or only those a plugin lowers before a library
    /// serializes them.
    every: bool,
}

impl KlibInlineTemplates {
    /// The platform's templates, when it serializes dependency bodies: for every inline call when
    /// `every`, else for the calls whose functions a plugin
    /// [expands](PluginHost::expands_dependency_inline_calls_of).
    pub(super) fn of(
        platform: Arc<dyn SemanticPlatform>,
        plugins: PluginHost,
        every: bool,
    ) -> Option<Self> {
        platform.klib_dependency_body_facts()?;
        Some(Self {
            platform,
            plugins,
            every,
        })
    }
}

impl DependencyInlineTemplates for KlibInlineTemplates {
    fn lower(
        &self,
        ir: &mut IrFile,
        target: ExternalCallableId,
    ) -> Option<DependencyInlineTemplate> {
        let realization = self.platform.external_callable(target)?;
        if !self.every
            && !realization
                .declaration_owner
                .is_some_and(|owner| self.plugins.expands_dependency_inline_calls_of(owner))
        {
            return None;
        }
        let bodies = self.platform.klib_dependency_body_facts()?;
        let selected = realization.klib_body_callable()?;
        // Checked source calls carry the source operand frame. Only a call that has already gone
        // through its producer plugin's call lowering can expand the compiled template.
        if selected.compiled_parameters().is_some() {
            return None;
        }
        let checked = crate::compiler::checked_klib_bodies::for_checked_klib_bodies(
            self.platform.as_ref(),
            bodies.bodies(),
            [selected],
            // A template reads only the checked type hierarchy, never builtin implementations.
            &[],
        )
        .ok()?;
        checked.type_hierarchy()?;
        let callees = TemplateCallees {
            declarations: bodies.bodies(),
            references: bodies.references(),
            source: self.platform.as_ref(),
            dependency_facts: &checked,
            compiler_implemented: &|callee| self.compiler_implemented(callee),
        };
        // An inline function expands from its prepared-inline copy, and a constructor, which is
        // never inline, from its declaration.
        let prepared = match realization.kind {
            crate::libraries::ExternalCallableKind::Constructor => bodies.bodies(),
            _ => bodies.inline_bodies(),
        };
        let first = ir.exprs.len();
        let Some(template) = lower_inline_template(ir, &realization, prepared, callees) else {
            crate::trace_compiler!(
                "lower",
                "inline dependency `{}` is not a KLIB declaration",
                realization.callable.name
            );
            return None;
        };
        let template = template
            .map_err(|decline| {
                crate::trace_compiler!("lower", "inline dependency template declined: {decline}");
            })
            .ok()?;
        // The body's own types name classes no source expression need name.
        let types = (first..ir.exprs.len())
            .filter_map(|expression| ir.checked_type(expression as crate::ir::ExprId))
            .collect::<Vec<_>>();
        crate::resolve::record_class_overrides(
            &mut ir.external_member_facts,
            self.platform.as_ref(),
            types.into_iter(),
        )
        .map_err(|member| {
            crate::trace_compiler!("lower", "inline dependency member {member:?} has no facts");
        })
        .ok()?;
        Some(DependencyInlineTemplate {
            function: template.function,
            name: realization.callable.name.to_string(),
            type_parameters: template.type_parameters,
            class_type_parameters: template.class_type_parameters,
        })
    }

    fn inline_property_getter(
        &self,
        property: crate::fir::ExternalPropertyId,
    ) -> Option<(ExternalCallableId, bool)> {
        let getter = self.platform.external_property(property)?.getter;
        let inline = self.platform.external_callable(getter)?.callable.inline;
        (inline != crate::libraries::InlineKind::None).then_some((getter, inline.must_inline()))
    }

    fn expands_every_call(&self) -> bool {
        self.every
    }

    fn compiler_implemented(&self, target: ExternalCallableId) -> bool {
        compiler_implemented(self.platform.as_ref(), &self.plugins, target)
    }
}

/// Whether the compiler, not its body, gives `target` its meaning: an intrinsic that replaces its
/// body, or a declaration one of `plugins` replaces the calls of.
pub(super) fn compiler_implemented(
    platform: &dyn SemanticPlatform,
    plugins: &PluginHost,
    target: ExternalCallableId,
) -> bool {
    platform
        .external_callable(target)
        .is_some_and(|realization| {
            realization
                .callable
                .compiler_intrinsic
                .is_some_and(crate::libraries::CompilerIntrinsic::replaces_its_body)
                || realization
                    .klib_body_callable()
                    .and_then(|callable| callable.declared_signature())
                    .and_then(
                        crate::libraries::DependencyCallableSignature::native_c_integer_conversion,
                    )
                    .is_some()
                || realization.declaration_owner.is_some_and(|owner| {
                    plugins.replaces_dependency_calls_of(owner)
                        || plugins.replaces_dependency_function(owner, &realization.callable.name)
                })
        })
}

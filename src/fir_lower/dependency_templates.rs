//! Inline dependency functions whose calls this file expands.
//!
//! A checked call of an inline dependency function is expanded at the call site as a call of a
//! same-module inline function is, from a template function in this file's common IR. Common
//! lowering does not read dependencies: the compiler supplies the templates through
//! [`DependencyInlineTemplates`], which lowers a dependency's own inline body into the file, and
//! lowering asks for each checked callee once per file.

use std::rc::Rc;

use crate::fir::ExternalCallableId;
use crate::fx_hash::HashMap;
use crate::ir::{FunId, IrFile};

/// A template a call of an inline dependency function expands.
#[derive(Clone, Debug)]
pub struct DependencyInlineTemplate {
    /// The inline-only function in this file whose body is the dependency's.
    pub function: FunId,
    /// The dependency function's source name, which its expansion frames are opened under.
    pub name: String,
    /// The semantic identities of the dependency function's type parameters, in declaration
    /// order: the template's types name them, and a call's substitutions bind them by ordinal.
    pub type_parameters: Vec<crate::types::TyParamName>,
    /// The semantic identities of the type parameters of a member's generic class, in declaration
    /// order: a call binds them from its dispatch receiver's type arguments.
    pub class_type_parameters: Vec<crate::types::TyParamName>,
}

/// The compiler's source of templates for inline dependency functions.
pub trait DependencyInlineTemplates {
    /// Lower the inline body of the dependency function `target` into `ir`, or `None` when it has
    /// no body this compilation can lower as a template. A declined template leaves `ir` as it
    /// was.
    fn lower(
        &self,
        ir: &mut IrFile,
        target: ExternalCallableId,
    ) -> Option<DependencyInlineTemplate>;

    /// Whether the compiler, not the body, gives `target` its meaning: a compiler intrinsic such
    /// as `typeOf`, whose serialized body only throws. Its call stays the checked call each target
    /// realizes, and is never expanded from a template. An intrinsic with a real body, which a
    /// target may realize only in part, keeps its template. A declaration whose calls a compiler
    /// plugin replaces is the compiler's too, as kotlinc runs that plugin before its inliner.
    fn compiler_implemented(&self, target: ExternalCallableId) -> bool;

    /// The getter of the dependency property `property`, and whether it must be inlined, when it
    /// is declared `inline`: a read of the property is then a call of that getter, expanded from its template.
    fn inline_property_getter(
        &self,
        _property: crate::fir::ExternalPropertyId,
    ) -> Option<(ExternalCallableId, bool)> {
        None
    }

    /// Whether this source expands every inline dependency call, so that a must-inline call
    /// without a template is unsupported. A compilation that writes a library expands only the
    /// calls a compiler plugin lowers, and keeps the others for the program that links it.
    fn expands_every_call(&self) -> bool;
}

/// The templates one file's lowering has asked for, each lowered at most once.
#[derive(Clone, Default)]
pub(crate) struct DependencyTemplateCache {
    source: Option<Rc<dyn DependencyInlineTemplates>>,
    lowered: HashMap<ExternalCallableId, Option<DependencyInlineTemplate>>,
}

impl std::fmt::Debug for DependencyTemplateCache {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DependencyTemplateCache")
            .field("source", &self.source.is_some())
            .field("lowered", &self.lowered)
            .finish()
    }
}

/// What a call of a dependency declaration that can be inlined becomes in this file.
pub(crate) enum DependencyInlineDecision {
    /// The call is expanded from the declaration's template.
    Expand(DependencyInlineTemplate),
    /// The call stays an ordinary call of the dependency declaration.
    Ordinary,
    /// The declaration must be inlined, this source expands every call, and no template exists:
    /// the call has no legal form.
    Unsupported,
}

impl DependencyTemplateCache {
    pub(crate) fn provide(&mut self, source: Rc<dyn DependencyInlineTemplates>) {
        self.source = Some(source);
    }

    /// Whether this compilation expands every inline dependency call from a template. A
    /// compilation without a template source, such as one whose dependencies are classfiles, calls
    /// every dependency function as declared.
    pub(crate) fn provides_templates(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|source| source.expands_every_call())
    }

    /// The inline getter of the dependency property `property`, if it has one.
    pub(crate) fn inline_property_getter(
        &self,
        property: crate::fir::ExternalPropertyId,
    ) -> Option<(ExternalCallableId, bool)> {
        self.source
            .as_ref()
            .and_then(|source| source.inline_property_getter(property))
    }

    /// Whether `target`'s call is the compiler's to realize rather than its body's to expand.
    pub(crate) fn compiler_implemented(&self, target: ExternalCallableId) -> bool {
        self.source
            .as_ref()
            .is_some_and(|source| source.compiler_implemented(target))
    }

    /// How a call of the inlinable dependency declaration `target` is realized: expanded from its
    /// template, an ordinary call, or unsupported. Every call of a dependency declaration, and
    /// every read of a dependency property's inline getter, decides through this one rule.
    pub(crate) fn inline_decision(
        &mut self,
        ir: &mut IrFile,
        target: ExternalCallableId,
        must_inline: bool,
    ) -> DependencyInlineDecision {
        if self.compiler_implemented(target) {
            return DependencyInlineDecision::Ordinary;
        }
        match self.template(ir, target).cloned() {
            Some(template) => DependencyInlineDecision::Expand(template),
            None if must_inline && self.provides_templates() => {
                DependencyInlineDecision::Unsupported
            }
            None => DependencyInlineDecision::Ordinary,
        }
    }

    /// The template of `target` in `ir`, lowering it the first time it is asked for.
    pub(crate) fn template(
        &mut self,
        ir: &mut IrFile,
        target: ExternalCallableId,
    ) -> Option<&DependencyInlineTemplate> {
        let source = self.source.as_ref()?;
        self.lowered
            .entry(target)
            .or_insert_with(|| source.lower(ir, target))
            .as_ref()
    }
}

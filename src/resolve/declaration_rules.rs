//! Declaration-time validity rules that a declaration's own shape and host decide: `tailrec` on
//! open members and the hosts `@JvmStatic` admits.

mod jvm_static;
mod tailrec;

pub(super) use jvm_static::JvmStaticHost;

use super::{Checker, CheckerScope};
use crate::ast::{ClassDecl, Decl, DeclId, FunDecl};
use crate::libraries::SourceMember;
use crate::types::any_member::AnyMember;
use crate::types::{Ty, TypeName};

impl Checker<'_> {
    /// The member rules a class body carries.
    pub(super) fn check_member_declaration_rules(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &ClassDecl,
        owner: Option<TypeName>,
        anonymous: bool,
    ) {
        self.report_local_enum(class);
        self.check_inherited_equality_implementation(class, owner);
        tailrec::check_members(self.diags, class, self.file.language.reference);
        let host = self.jvm_static_host(class, owner, anonymous);
        for method in &class.methods {
            self.check_jvm_static_function(scope, method, host);
        }
        // An enum entry's body is an anonymous subclass, which no `@JvmStatic` member fits.
        for method in class.enum_entries.iter().flat_map(|entry| &entry.methods) {
            self.check_jvm_static_function(scope, method, JvmStaticHost::Elsewhere);
        }
    }

    /// Data objects provide identity-based equality and hashing. Check the source method's
    /// resolved input types even if its own result or inherited override is invalid.
    pub(super) fn check_data_object_any_member(
        &mut self,
        source: Option<SourceMember>,
        function: &FunDecl,
        parameters: &[Ty],
    ) {
        let (Some(SourceMember::Class { file, owner, .. }), Some(override_span)) =
            (source, function.override_span)
        else {
            return;
        };
        if file != self.file_index || function.receiver.is_some() {
            return;
        }
        let Decl::Class(class) = self.file.decl(DeclId(owner)) else {
            return;
        };
        if class.is_data
            && class.is_singleton()
            && matches!(
                AnyMember::from_input_signature(&function.name, None, parameters),
                Some(AnyMember::Equals | AnyMember::HashCode)
            )
        {
            self.diags.error_named(
                override_span,
                crate::diag::names::DATA_OBJECT_CUSTOM_EQUALS_OR_HASH_CODE,
                "Data object cannot have a custom implementation of 'equals' or 'hashCode'.",
            );
        }
    }

    /// Report mixed function supertypes from the checked types of the written parent references.
    pub(super) fn check_class_function_supertypes(&mut self, class: &ClassDecl) {
        if self.discover_anonymous_captures || self.signature_defaults_only {
            return;
        }
        let written = class
            .supertypes
            .iter()
            .map(|reference| reference.span)
            .chain(class.base_class_span)
            .filter_map(|span| {
                let key = (span.lo, span.hi);
                let ty = self
                    .resolved_declaration_types
                    .get(&key)
                    .or_else(|| self.resolved_type_tys.get(&key))
                    .copied()?;
                (!ty.mentions_error()).then_some((span, ty))
            });
        if let Some(span) = crate::symbol_resolver::mixed_function_supertype_span(self, written) {
            self.diags.error_named(
                span,
                crate::diag::names::MIXING_SUSPEND_AND_NON_SUSPEND_SUPERTYPES,
                "Mixing suspend and non-suspend supertypes is not allowed.",
            );
        }
    }

    /// `enum` does not apply to a local class. The report sits on the `enum` keyword.
    fn report_local_enum(&mut self, class: &ClassDecl) {
        if !class.is_enum() {
            return;
        }
        let Some(declaration) = self.file.decls.iter().copied().find(|&id| {
            matches!(
                self.file.decl(id),
                crate::ast::Decl::Class(found) if found.span == class.span
            )
        }) else {
            return;
        };
        if !self.file.is_local_declaration(declaration) {
            return;
        }
        // A local classifier's prefix is not recorded: the parser consumes it before the enum
        // parser, and that parser's span starts on the `enum` keyword.
        let keyword = self
            .file
            .declaration_prefixes
            .at(class.name_span.lo)
            .and_then(|prefix| {
                self.file
                    .declaration_prefixes
                    .keywords(prefix)
                    .iter()
                    .find(|(modifier, _)| *modifier == crate::ast::ModifierKeyword::Enum)
                    .map(|(_, span)| *span)
            })
            .unwrap_or_else(|| {
                // `enum` is four source bytes, and the class span starts on that keyword.
                crate::diag::Span::new(class.span.lo, class.span.lo.saturating_add(4))
            });
        self.diags.error(
            keyword,
            "modifier 'enum' is not applicable to 'local class'.",
        );
    }

    /// Check a top-level function, whose `@JvmStatic` has no host.
    pub(super) fn check_top_level_function(
        &mut self,
        scope: &CheckerScope<'_>,
        function: &FunDecl,
        declaration: DeclId,
    ) {
        self.check_jvm_static_function(scope, function, JvmStaticHost::Elsewhere);
        self.check_top_level_fun(scope, function, declaration);
    }
}

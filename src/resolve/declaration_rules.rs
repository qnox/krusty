//! The `Checker`'s side of the declaration checkers: it resolves a declaration's host and
//! annotation identities into the subjects [`super::checkers`] inspects, and runs the registry.

use super::checkers::{
    self, ClassSubject, FunctionHost, FunctionSubject, MemberSubject, Reporter, SourceSpans,
};
use super::{class_declaration_label, Checker, CheckerScope};
use crate::ast::{ClassDecl, Decl, DeclId, FunDecl, ModifierKeyword};
use crate::diag::{names, Span};
use crate::libraries::SourceMember;
use crate::symbol_source::SymbolSource;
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
        if !anonymous {
            self.reject_local_class_in_inline_body(class);
        }
        self.report_local_enum(class);
        self.check_inherited_equality_implementation(class, owner);
        self.check_class_declaration(class);
        let host = self.function_host(class, owner, anonymous);
        for method in &class.methods {
            self.check_function_declaration(scope, method, host);
        }
    }

    /// Run the registry's class checks on `class`.
    fn check_class_declaration(&mut self, class: &ClassDecl) {
        let subject = ClassSubject {
            members_overridable: class.is_open() || class.is_abstract() || class.is_interface(),
            members: class
                .methods
                .iter()
                .map(|method| MemberSubject {
                    spans: SourceSpans {
                        default: method.signature_span,
                        modifiers: method
                            .tailrec_span
                            .map(|span| (ModifierKeyword::Tailrec, span))
                            .into_iter()
                            .collect(),
                        annotations: Vec::new(),
                        name: None,
                    },
                    is_tailrec: method.is_tailrec(),
                    is_open_or_abstract: method.is_open() || method.is_abstract(),
                })
                .collect(),
        };
        let mut reporter = Reporter::new(
            self.diags,
            self.file.language.reference,
            &self.active_lexical_policies,
        );
        checkers::check_class(self.compilation_target, &subject, &mut reporter);
    }

    /// Run the registry's function checks on `function`, held by `host`.
    pub(super) fn check_function_declaration(
        &mut self,
        scope: &CheckerScope<'_>,
        function: &FunDecl,
        host: FunctionHost,
    ) {
        let annotations = ["kotlin/jvm/JvmStatic", "kotlin/jvm/Synchronized"]
            .into_iter()
            .filter_map(|identity| {
                let annotation =
                    self.resolved_annotation_in_scope(scope, &function.annotations, identity)?;
                Some((
                    crate::types::type_name(identity),
                    Span::new(annotation.at, annotation.span.hi),
                ))
            })
            .collect();
        let subject = FunctionSubject {
            spans: SourceSpans {
                default: function.signature_span,
                modifiers: Vec::new(),
                annotations,
                name: None,
            },
            host,
            is_override: function.is_override(),
            is_public: function.visibility.is_public(),
            is_suspend: function.is_suspend(),
        };
        let mut reporter = Reporter::new(
            self.diags,
            self.file.language.reference,
            &self.active_lexical_policies,
        );
        checkers::check_function(self.compilation_target, &subject, &mut reporter);
    }

    /// The declaration that holds `class`'s functions, as far as the host-dependent checks go.
    fn function_host(
        &self,
        class: &ClassDecl,
        owner: Option<TypeName>,
        anonymous: bool,
    ) -> FunctionHost {
        if !class.is_singleton() || anonymous {
            return FunctionHost::Elsewhere;
        }
        let Some(owner) = owner else {
            return FunctionHost::Elsewhere;
        };
        let outer = owner
            .nested_owner()
            .and_then(|outer| self.fed_source().classifier(outer))
            .filter(|outer| {
                outer
                    .companion_object
                    .as_ref()
                    .is_some_and(|(_, companion)| *companion == owner)
            });
        match outer {
            Some(outer) => FunctionHost::Companion {
                of_interface: outer.is_interface(),
            },
            None => FunctionHost::NamedObject,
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
        if file != self.file_index || function.receiver.is_some() || function.context_count != 0 {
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
        if !self.file.is_local_classifier(declaration) {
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
        self.diags.error_named(
            keyword,
            crate::diag::names::WRONG_MODIFIER_TARGET,
            "Modifier 'enum' is not applicable to 'local class'.",
        );
    }

    /// A named object or an interface cannot be declared by a function body. A companion object is
    /// reported for its modifier or its nesting instead, and an interface that is a
    /// member of a local classifier is reported as a nested classifier instead.
    pub(super) fn report_local_object_or_interface(
        &mut self,
        class: &ClassDecl,
        declaration: DeclId,
        is_anonymous_object: bool,
    ) {
        if !self.file.is_local_classifier(declaration) {
            return;
        }
        let local_header_span = if class.name_span.hi > class.span.lo {
            Span::new(class.span.lo, class.name_span.hi)
        } else {
            class.span
        };
        if class.is_singleton()
            && !is_anonymous_object
            && !self.file.is_companion_object(declaration)
        {
            self.diags.error_named(
                local_header_span,
                names::LOCAL_OBJECT_NOT_ALLOWED,
                format!(
                    "Named object '{}' cannot be local. Try to use an anonymous object instead.",
                    class_declaration_label(&class.name)
                ),
            );
        }
        if class.is_interface() && !self.file.is_member_classifier(declaration) {
            self.diags.error_named(
                local_header_span,
                names::LOCAL_INTERFACE_NOT_ALLOWED,
                format!(
                    "Interface '{}' cannot be local. Try to use an anonymous object or abstract \
                     class instead.",
                    class_declaration_label(&class.name)
                ),
            );
        }
    }

    /// Check a top-level function, whose `@JvmStatic` has no host.
    pub(super) fn check_top_level_function(
        &mut self,
        scope: &CheckerScope<'_>,
        function: &FunDecl,
        declaration: DeclId,
    ) {
        self.check_function_declaration(scope, function, FunctionHost::Elsewhere);
        self.check_top_level_fun(scope, function, declaration);
    }
}

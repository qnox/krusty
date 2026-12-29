//! Pass-1 signature-default container and member selection helpers for lexical body checking.

use super::*;

impl Checker<'_> {
    pub(super) fn selected_signature_default_container(
        &self,
        declaration: Option<crate::fir::DeclarationId>,
    ) -> bool {
        self.signature_defaults_only
            && declaration.is_some_and(|declaration| {
                self.selected_stable_default_containers
                    .as_ref()
                    .is_some_and(|selected| selected.contains(&declaration))
            })
    }

    pub(super) fn selected_signature_default_source_member(
        &self,
        member: crate::libraries::SourceMember,
    ) -> bool {
        self.signature_defaults_only
            && self
                .active_declarations
                .zip(self.resolved_index)
                .and_then(|(active, index)| {
                    active.source_member_declaration(self.file, index, member)
                })
                .is_some_and(|declaration| {
                    self.selected_stable_body_declarations
                        .as_ref()
                        .is_some_and(|selected| selected.contains(&declaration))
                })
    }

    pub(super) fn selected_signature_default_source_member_container(
        &self,
        member: crate::libraries::SourceMember,
    ) -> bool {
        let declaration = self
            .active_declarations
            .zip(self.resolved_index)
            .and_then(|(active, index)| active.source_member_declaration(self.file, index, member));
        self.selected_signature_default_container(declaration)
    }

    pub(super) fn selected_signature_default_constructor_container(
        &self,
        class: DeclId,
        secondary: Option<usize>,
    ) -> bool {
        let declaration = self.active_declarations.and_then(|active| {
            let secondary = secondary
                .map(|index| u32::try_from(index).expect("too many secondary constructors"));
            active.constructor_declaration(class, secondary)
        });
        self.selected_signature_default_container(declaration)
    }

    pub(super) fn selected_signature_default_class_body_property_container(
        &self,
        class: DeclId,
        index: usize,
    ) -> bool {
        let declaration = self.active_declarations.and_then(|active| {
            active.class_body_property_declaration(
                class,
                u32::try_from(index).expect("too many class properties"),
            )
        });
        self.selected_signature_default_container(declaration)
    }

    pub(super) fn selected_signature_default_class_initializer_container(
        &self,
        class: DeclId,
        index: usize,
    ) -> bool {
        let declaration = self.active_declarations.and_then(|active| {
            active.class_initializer_declaration(
                class,
                u32::try_from(index).expect("too many class initializers"),
            )
        });
        self.selected_signature_default_container(declaration)
    }

    pub(super) fn selected_signature_default_enum_entry_args(
        &self,
        entry: &crate::ast::AstEnumEntry,
    ) -> bool {
        if !self.signature_defaults_only {
            return false;
        }
        let Some(index) = self.resolved_index else {
            return false;
        };
        self.selected_stable_default_containers
            .iter()
            .flatten()
            .chain(self.selected_stable_body_declarations.iter().flatten())
            .filter_map(|declaration| index.declaration_range(*declaration))
            .any(|range| {
                entry.args.iter().any(|arg| {
                    self.file
                        .expr_span(*arg)
                        .is_some_and(|arg_span| arg_span.lo <= range.lo && range.hi <= arg_span.hi)
                })
            })
    }

    pub(super) fn selected_signature_default_enum_entry_property_container(
        &self,
        class: DeclId,
        entry: usize,
        property: usize,
    ) -> bool {
        let declaration = self.active_declarations.and_then(|active| {
            active.enum_entry_property_declaration(
                class,
                u32::try_from(entry).expect("too many enum entries"),
                u32::try_from(property).expect("too many enum-entry properties"),
            )
        });
        self.selected_signature_default_container(declaration)
    }

    pub(super) fn selected_signature_default_enum_entry_initializer_container(
        &self,
        class: DeclId,
        entry: usize,
        index: usize,
    ) -> bool {
        let declaration = self.active_declarations.and_then(|active| {
            active.enum_entry_initializer_declaration(
                class,
                u32::try_from(entry).expect("too many enum entries"),
                u32::try_from(index).expect("too many enum-entry initializers"),
            )
        });
        self.selected_signature_default_container(declaration)
    }

    pub(super) fn selected_signature_default_constructor(
        &self,
        class: DeclId,
        secondary: Option<usize>,
    ) -> bool {
        self.signature_defaults_only
            && self
                .selected_stable_body_declarations
                .as_ref()
                .is_some_and(|selected| {
                    let Some(active) = self.active_declarations else {
                        return false;
                    };
                    let Some(classifier) = active.classifier_declaration(class) else {
                        return false;
                    };
                    selected.iter().any(|declaration| {
                        let Some(anchor) = self
                            .resolved_index
                            .and_then(|index| index.declaration_anchor(*declaration))
                        else {
                            return false;
                        };
                        anchor.kind == crate::fir::DeclarationKind::Constructor
                            && anchor.owner.is_some_and(|owner| {
                                owner == classifier
                                    || active.same_parser_declaration(owner, classifier)
                            })
                            && anchor.sibling
                                == secondary.map_or(0, |index| {
                                    u32::try_from(index + 1)
                                        .expect("too many secondary constructors")
                                })
                    })
                })
    }

    pub(super) fn has_selected_signature_default_class_init_or_property(
        &self,
        class: DeclId,
        cl: &ClassDecl,
    ) -> bool {
        self.signature_defaults_only
            && ((0..cl.body_props.len()).any(|bp_index| {
                self.selected_signature_default_class_body_property_container(class, bp_index)
            }) || cl.init_order.iter().enumerate().any(|(step_index, step)| {
                matches!(step, ClassInit::Block(_))
                    && self
                        .selected_signature_default_class_initializer_container(class, step_index)
            }))
    }

    fn checking_pass_two_capture_discovery(&self) -> bool {
        self.discovers_captures_at_construction && self.discover_anonymous_captures
    }

    pub(super) fn class_method_is_selected(
        &self,
        source_member: crate::libraries::SourceMember,
        method: &FunDecl,
        default_owned_class: bool,
    ) -> bool {
        if self.signature_defaults_only {
            default_owned_class
                || self.selected_signature_default_source_member(source_member)
                || self.selected_signature_default_source_member_container(source_member)
        } else {
            (method.is_inline() && self.checking_pass_two_capture_discovery())
                || self
                    .selected_body_declarations
                    .as_ref()
                    .is_none_or(|selected| selected.contains(&method.span))
        }
    }

    pub(super) fn class_secondary_constructor_is_selected(
        &self,
        class: DeclId,
        sc_index: usize,
        sc: &SecondaryCtor,
        default_owned_class: bool,
    ) -> bool {
        if self.signature_defaults_only {
            default_owned_class
                || self.selected_signature_default_constructor(class, Some(sc_index))
                || self.selected_signature_default_constructor_container(class, Some(sc_index))
        } else {
            self.selected_body_declarations
                .as_ref()
                .is_none_or(|selected| selected.contains(&sc.span))
        }
    }

    pub(super) fn class_body_property_is_selected(
        &self,
        class: DeclId,
        bp_index: usize,
        bp: &PropDecl,
        default_owned_class: bool,
    ) -> bool {
        if self.signature_defaults_only && !default_owned_class {
            self.selected_signature_default_class_body_property_container(class, bp_index)
        } else {
            ((bp.getter_inline || bp.setter.as_ref().is_some_and(|setter| setter.is_inline))
                && self.checking_pass_two_capture_discovery())
                || self
                    .selected_body_declarations
                    .as_ref()
                    .is_none_or(|selected| {
                        selected.contains(&bp.span)
                            || bp.getter.as_ref().is_some_and(|body| {
                                fun_body_expr(body)
                                    .and_then(|root| self.file.expr_span(root))
                                    .is_some_and(|span| selected.contains(&span))
                            })
                            || bp
                                .setter
                                .as_ref()
                                .and_then(|setter| setter.body.as_ref())
                                .is_some_and(|body| {
                                    fun_body_expr(body)
                                        .and_then(|root| self.file.expr_span(root))
                                        .is_some_and(|span| selected.contains(&span))
                                })
                    })
        }
    }

    pub(super) fn class_property_accessor_is_selected(
        &self,
        body: &FunBody,
        accessor_inline: bool,
    ) -> bool {
        self.should_check_selected_fun_body(body)
            || (!self.signature_defaults_only
                && accessor_inline
                && self.checking_pass_two_capture_discovery())
    }

    pub(super) fn class_ordinary_property_body_is_selected(
        &self,
        class: DeclId,
        bp_index: usize,
        bp: &PropDecl,
        default_owned_class: bool,
    ) -> bool {
        if self.signature_defaults_only && !default_owned_class {
            self.selected_signature_default_class_body_property_container(class, bp_index)
        } else {
            self.selected_body_declarations
                .as_ref()
                .is_none_or(|selected| selected.contains(&bp.span))
        }
    }

    pub(super) fn class_initializer_is_selected(
        &self,
        class: DeclId,
        step_index: usize,
        block: ExprId,
        default_owned_class: bool,
    ) -> bool {
        if self.signature_defaults_only && !default_owned_class {
            self.selected_signature_default_class_initializer_container(class, step_index)
        } else {
            self.selected_body_declarations
                .as_ref()
                .is_none_or(|selected| {
                    self.file
                        .expr_span(block)
                        .is_some_and(|span| selected.contains(&span))
                })
        }
    }

    pub(super) fn check_signature_default_class_header_expressions(
        &mut self,
        scope: &CheckerScope<'_>,
        class: DeclId,
        cl: &ClassDecl,
        source_primary_params: &[Ty],
        default_owned_class: bool,
    ) {
        if !self.signature_defaults_only {
            return;
        }
        let selected_primary_default = self.selected_signature_default_constructor(class, None);
        crate::trace_compiler!(
            "fir",
            "Pass 1 default class context class={} parser={class:?} selected_primary={selected_primary_default}",
            cl.name,
        );
        if default_owned_class
            || (selected_primary_default
                && !self.selected_signature_default_constructor_container(class, None))
        {
            return;
        }
        let header_scope = scope.child(ScopeKind::Block);
        for (parameter, &ty) in cl.props.iter().zip(source_primary_params) {
            self.declare(&header_scope, &parameter.name, ty, parameter.is_var);
            self.record_lexical_declaration(
                &header_scope,
                &parameter.name,
                lexical_bindings::LexicalValueRole::Parameter(parameter.declaration_span),
            );
        }
        self.with_this_unavailable(ConstructorHeader::Primary, |checker| {
            for &argument in &cl.base_args {
                checker.expr(&header_scope, argument);
            }
            for delegation in &cl.interface_delegations {
                checker.expr(&header_scope, delegation.value);
            }
        });
    }
}

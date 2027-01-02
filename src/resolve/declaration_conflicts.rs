//! The `Checker`'s side of the declaration-conflict checks.
//!
//! A scope's declarations conflict with each other, so no single declaration can be checked when
//! it is reached: the first of a group has been checked before its twin is seen, and kotlinc
//! reports every member of the group with the whole group listed. The `Checker` therefore records
//! each declaration of a scope as it types it, and [`Checker::report_declaration_conflicts`]
//! groups the records by scope, space and name and hands each group of two or more to the registry.

use std::collections::BTreeMap;

use super::checkers::{
    self, ConflictGroup, ConflictSpace, GroupListing, GroupedDeclaration, Reporter,
};
use super::declaration_rendering;
use super::scope::ScopeFrame;
use super::Checker;
use crate::diag::Span;
use crate::types::{Ty, TypeName};

/// What a declaration is rendered from. The rendering needs symbol queries, so it waits until a
/// group is known to conflict.
#[derive(Clone, Copy)]
enum DeclarationShape {
    LocalVariable {
        ty: Ty,
        mutable: bool,
    },
    ValueParameter {
        ty: Ty,
        vararg: bool,
        defaulted: bool,
    },
    TypeParameter,
    EnumEntry {
        enum_class: TypeName,
    },
    MemberProperty {
        ty: Ty,
        mutable: bool,
    },
}

struct RecordedDeclaration {
    name_span: Span,
    shape: DeclarationShape,
    /// The name an unresolved reference left in the type of a property, which kotlinc's rendering
    /// of that error type spells out.
    unresolved_name: Option<String>,
}

/// The declarations the `Checker` has typed, by the scope that holds them.
#[derive(Default)]
pub(super) struct DeclarationConflicts {
    groups: BTreeMap<(ScopeFrame, ConflictSpace, String), Vec<RecordedDeclaration>>,
    /// The scope of each class's properties, by the class declaration of the file being checked.
    member_property_scopes: std::collections::HashMap<u32, ScopeFrame>,
}

impl DeclarationConflicts {
    fn member_property_scope(&mut self, class: crate::ast::DeclId) -> ScopeFrame {
        *self
            .member_property_scopes
            .entry(class.0)
            .or_insert_with(ScopeFrame::next)
    }

    fn record(
        &mut self,
        frame: ScopeFrame,
        space: ConflictSpace,
        name: &str,
        declaration: RecordedDeclaration,
    ) {
        let group = self
            .groups
            .entry((frame, space, name.to_string()))
            .or_default();
        // A declaration the `Checker` types again, as inference retries a lambda, is one
        // declaration, which its identifier's position identifies.
        if group
            .iter()
            .all(|recorded| recorded.name_span != declaration.name_span)
        {
            group.push(declaration);
        }
    }
}

impl Checker<'_> {
    /// Record a local variable the current scope declares, with the type it was bound to.
    pub(super) fn record_local_variable_declaration(
        &mut self,
        frame: ScopeFrame,
        name: &str,
        name_span: Span,
        ty: Ty,
        mutable: bool,
    ) {
        // An unnamed local binds nothing.
        if name == "_" {
            return;
        }
        self.declaration_conflicts.record(
            frame,
            ConflictSpace::LocalVariables,
            name,
            RecordedDeclaration {
                name_span,
                shape: DeclarationShape::LocalVariable { ty, mutable },
                unresolved_name: None,
            },
        );
    }

    /// Record the local variable a `val`, `var`, `lateinit` or delegated statement declares.
    pub(super) fn record_local_statement_declaration(
        &mut self,
        scope: &super::CheckerScope<'_>,
        statement: crate::ast::StmtId,
        ty: Ty,
        mutable: bool,
    ) {
        let (crate::ast::Stmt::Local {
            name, name_span, ..
        }
        | crate::ast::Stmt::LocalLateinit {
            name, name_span, ..
        }
        | crate::ast::Stmt::LocalDelegate {
            name, name_span, ..
        }) = self.file.stmt(statement)
        else {
            return;
        };
        // A local the parser generated for a desugaring is no source declaration.
        if self.file.generated_locals.contains(&statement) {
            return;
        }
        self.record_local_variable_declaration(scope.frame(), name, *name_span, ty, mutable);
    }

    /// Record a value parameter of the parameter list `frame` identifies.
    pub(super) fn record_value_parameter_declaration(
        &mut self,
        frame: ScopeFrame,
        parameter: &crate::ast::Param,
        ty: Ty,
    ) {
        let Some(name_span) = parameter.name_span else {
            return;
        };
        self.declaration_conflicts.record(
            frame,
            ConflictSpace::ValueParameters,
            &parameter.name,
            RecordedDeclaration {
                name_span,
                shape: DeclarationShape::ValueParameter {
                    ty,
                    vararg: parameter.is_vararg,
                    defaulted: parameter.default.is_some(),
                },
                unresolved_name: None,
            },
        );
    }

    /// Record the type parameters the declaration starting at `declaration_start` declares.
    pub(super) fn record_type_parameter_declarations(
        &mut self,
        declaration_start: u32,
        names: &[String],
    ) {
        let Some(spans) = self.file.type_parameter_name_spans.get(&declaration_start) else {
            return;
        };
        let list = ScopeFrame::next();
        for (name, name_span) in names.iter().zip(spans) {
            self.declaration_conflicts.record(
                list,
                ConflictSpace::TypeParameters,
                name,
                RecordedDeclaration {
                    name_span: *name_span,
                    shape: DeclarationShape::TypeParameter,
                    unresolved_name: None,
                },
            );
        }
    }

    /// Record the parameters of a class's primary constructor, `val` and `var` ones included, as
    /// one parameter list. A parameter the parser synthesized has no name span and declares nothing
    /// a source conflicts with.
    pub(super) fn record_primary_constructor_parameter_declarations(
        &mut self,
        scope: &super::CheckerScope<'_>,
        class_decl: crate::ast::DeclId,
        owner: Option<TypeName>,
        class: &crate::ast::ClassDecl,
    ) {
        let list = ScopeFrame::next();
        let properties = self.declaration_conflicts.member_property_scope(class_decl);
        for (position, parameter) in class
            .props
            .iter()
            .enumerate()
            .filter(|(_, parameter)| parameter.span.lo != parameter.span.hi)
        {
            let ty = self.type_ref_ty_silent(scope, &parameter.ty);
            let hidden = parameter.is_property
                && self.is_deprecated_hidden_declaration(
                    self.member_property_declaration(class_decl, owner, position, true),
                );
            if parameter.is_property && !hidden {
                self.declaration_conflicts.record(
                    properties,
                    ConflictSpace::MemberProperties,
                    &parameter.name,
                    RecordedDeclaration {
                        name_span: parameter.span,
                        shape: DeclarationShape::MemberProperty {
                            ty,
                            mutable: parameter.is_var,
                        },
                        unresolved_name: None,
                    },
                );
            }
            self.declaration_conflicts.record(
                list,
                ConflictSpace::ValueParameters,
                &parameter.name,
                RecordedDeclaration {
                    name_span: parameter.span,
                    shape: DeclarationShape::ValueParameter {
                        ty,
                        vararg: parameter.is_vararg,
                        defaulted: parameter.default.is_some(),
                    },
                    unresolved_name: None,
                },
            );
        }
    }

    /// Record the entries of the enum class `enum_class`.
    pub(super) fn record_enum_entry_declarations(
        &mut self,
        enum_class: TypeName,
        entries: &[crate::ast::AstEnumEntry],
    ) {
        let list = ScopeFrame::next();
        for entry in entries {
            self.declaration_conflicts.record(
                list,
                ConflictSpace::EnumEntries,
                &entry.name,
                RecordedDeclaration {
                    name_span: entry.span,
                    shape: DeclarationShape::EnumEntry { enum_class },
                    unresolved_name: None,
                },
            );
        }
    }

    /// Whether `declaration` is hidden by a `@Deprecated(level = HIDDEN)` application, which keeps
    /// it out of every conflict.
    pub(super) fn is_deprecated_hidden_declaration(
        &self,
        declaration: Option<crate::fir::DeclarationId>,
    ) -> bool {
        let (Some(index), Some(declaration)) = (self.resolved_index, declaration) else {
            return false;
        };
        index
            .declaration_applied_annotations(declaration)
            .iter()
            .any(crate::types::ResolvedAnnotation::is_deprecated_hidden)
    }

    /// Record a property the class `class` declares in its body, typed `ty`, among the properties
    /// of that class. The class's primary-constructor properties join the same scope.
    pub(super) fn record_body_property_declaration(
        &mut self,
        class: crate::ast::DeclId,
        property: &crate::ast::PropDecl,
        ty: Ty,
        hidden: bool,
        diagnostics_from: usize,
    ) {
        if hidden || property.receiver.is_some() || !property.context_params.is_empty() {
            return;
        }
        let frame = self.declaration_conflicts.member_property_scope(class);
        // A property whose type failed to resolve is the type of the first unresolved reference
        // its declaration reported.
        let unresolved_name = (ty == Ty::Error)
            .then(|| {
                self.diags.diags[diagnostics_from..]
                    .iter()
                    .filter(|diagnostic| {
                        diagnostic.name == Some(crate::diag::names::UNRESOLVED_REFERENCE)
                    })
                    .find_map(|diagnostic| {
                        crate::diagnostic_wording::unresolved_reference_subject(&diagnostic.msg)
                            .map(str::to_string)
                    })
            })
            .flatten();
        self.declaration_conflicts.record(
            frame,
            ConflictSpace::MemberProperties,
            &property.name,
            RecordedDeclaration {
                name_span: property.name_span,
                shape: DeclarationShape::MemberProperty {
                    ty,
                    mutable: property.is_var,
                },
                unresolved_name,
            },
        );
    }

    /// Report every group of declarations that share a name, once the file is checked.
    pub(super) fn report_declaration_conflicts(&mut self) {
        let recorded = std::mem::take(&mut self.declaration_conflicts.groups);
        let groups = {
            let source = self.fed_source();
            recorded
                .into_iter()
                .filter(|(_, declarations)| declarations.len() > 1)
                .map(|((_, space, name), mut declarations)| {
                    declarations.sort_by_key(|declaration| declaration.name_span.lo);
                    ConflictGroup {
                        declarations: declarations
                            .iter()
                            .map(|declaration| GroupedDeclaration {
                                name: declaration.name_span,
                                display: match declaration.shape {
                                    DeclarationShape::LocalVariable { ty, mutable } => {
                                        declaration_rendering::local_variable(
                                            &source, &name, ty, mutable,
                                        )
                                    }
                                    DeclarationShape::ValueParameter {
                                        ty,
                                        vararg,
                                        defaulted,
                                    } => declaration_rendering::value_parameter(
                                        &source, &name, ty, vararg, defaulted,
                                    ),
                                    DeclarationShape::TypeParameter => name.clone(),
                                    DeclarationShape::MemberProperty { ty, mutable } => {
                                        declaration_rendering::member_property(
                                            &source,
                                            &name,
                                            ty,
                                            mutable,
                                            declaration.unresolved_name.as_deref(),
                                        )
                                    }
                                    DeclarationShape::EnumEntry { enum_class } => {
                                        declaration_rendering::enum_entry(
                                            &source, &name, enum_class,
                                        )
                                    }
                                },
                            })
                            .collect(),
                        listing: match space {
                            ConflictSpace::EnumEntries | ConflictSpace::MemberProperties => {
                                GroupListing::OtherMembers
                            }
                            _ => GroupListing::EveryMember,
                        },
                    }
                })
                .collect::<Vec<_>>()
        };
        for group in &groups {
            let mut reporter = Reporter::new(
                self.diags,
                self.file.language.reference,
                &self.active_lexical_policies,
            );
            checkers::check_conflict_group(self.compilation_target, group, &mut reporter);
        }
    }
}

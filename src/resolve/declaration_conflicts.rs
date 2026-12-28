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
}

/// The declarations the `Checker` has typed, by the scope that holds them.
#[derive(Default)]
pub(super) struct DeclarationConflicts {
    groups: BTreeMap<(ScopeFrame, ConflictSpace, String), Vec<RecordedDeclaration>>,
}

impl DeclarationConflicts {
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
        class: &crate::ast::ClassDecl,
    ) {
        let list = ScopeFrame::next();
        for parameter in class
            .props
            .iter()
            .filter(|parameter| parameter.span.lo != parameter.span.hi)
        {
            let ty = self.type_ref_ty_silent(scope, &parameter.ty);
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
                },
            );
        }
    }

    /// Record the properties of the class `cl`, the ones its primary constructor declares and the
    /// ones its body declares, as one scope. A primary property has the type its parameter
    /// declares; a body property has the type its published signature resolved. A body property
    /// without a published signature declares nothing a conflict can be listed from.
    pub(super) fn record_member_property_declarations(
        &mut self,
        scope: &super::CheckerScope<'_>,
        class_decl: crate::ast::DeclId,
        owner: Option<TypeName>,
        cl: &crate::ast::ClassDecl,
    ) {
        let Some(index) = self.resolved_index else {
            return;
        };
        let is_hidden = |declaration| {
            index
                .declaration_applied_annotations(declaration)
                .iter()
                .any(crate::types::ResolvedAnnotation::is_deprecated_hidden)
        };
        let mut recorded = Vec::new();
        for (position, parameter) in cl.props.iter().enumerate() {
            if !parameter.is_property || parameter.span.lo == parameter.span.hi {
                continue;
            }
            let declaration = self.member_property_declaration(class_decl, owner, position, true);
            if declaration.is_some_and(is_hidden) {
                continue;
            }
            let ty = self.type_ref_ty_silent(scope, &parameter.ty);
            recorded.push((parameter.name.clone(), parameter.span, ty, parameter.is_var));
        }
        for (position, property) in cl.body_props.iter().enumerate() {
            if property.receiver.is_some() || !property.context_params.is_empty() {
                continue;
            }
            let Some(declaration) =
                self.member_property_declaration(class_decl, owner, position, false)
            else {
                continue;
            };
            if is_hidden(declaration) {
                continue;
            }
            let Some(ty) = index
                .signature(declaration)
                .map(|signature| signature.result.get())
            else {
                continue;
            };
            let mutable = index
                .property_for_declaration(declaration)
                .and_then(|property| index.property(property))
                .is_some_and(|property| property.mutable);
            recorded.push((property.name.clone(), property.name_span, ty, mutable));
        }
        let list = ScopeFrame::next();
        for (name, name_span, ty, mutable) in recorded {
            self.declaration_conflicts.record(
                list,
                ConflictSpace::MemberProperties,
                &name,
                RecordedDeclaration {
                    name_span,
                    shape: DeclarationShape::MemberProperty { ty, mutable },
                },
            );
        }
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
                                            &source, &name, ty, mutable,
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

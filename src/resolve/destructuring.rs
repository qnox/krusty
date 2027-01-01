//! Resolution of destructuring declarations.
//!
//! A positional entry calls `componentN`. A name-based entry reads the property the parser
//! recorded. An explicit `_ = property` still performs that read and discards the value. An
//! implicit name-based `_` is rejected and reads nothing.

use super::*;
use crate::ast::DestructureProperty;

/// Checked decision for one destructuring entry: the selected `componentN` or property accessor
/// call, plus the compile-time constant when a name-based entry reads a `const val`.
#[derive(Clone, Debug)]
pub struct DestructureComponentTarget {
    pub operator: Box<ResolvedOperatorCall>,
    pub compile_time_constant: Option<crate::libraries::LibraryConst>,
}

impl DestructureComponentTarget {
    pub(super) fn call(operator: ResolvedOperatorCall) -> Self {
        Self {
            operator: Box::new(operator),
            compile_time_constant: None,
        }
    }
}

impl std::ops::Deref for DestructureComponentTarget {
    type Target = ResolvedOperatorCall;

    fn deref(&self) -> &Self::Target {
        &self.operator
    }
}

impl super::selected_external_members::SelectsExternalMembers for DestructureComponentTarget {
    fn selected_external_members(
        &self,
        record: &mut dyn FnMut(super::selected_external_members::SelectedExternal),
    ) {
        self.operator.selected_external_members(record);
    }
}

impl Checker<'_> {
    pub(super) fn stmt_destructure(
        &mut self,
        scope: &CheckerScope<'_>,
        s: StmtId,
        entries: Vec<crate::ast::DestructureEntry>,
        init: ExprId,
    ) {
        let it = self.expr(scope, init);
        let span = self.file.stmt_spans[s.0 as usize];
        // Destructuring requires the initializer to be a known reference type whose class
        // declares `component1..N` (e.g. a krusty `data class`). Anything else is rejected,
        // never miscompiled.
        let source_props = self.file.destructuring.source_properties.get(&s.0).cloned();
        let entry_types = self.file.destructuring.entry_types.get(&s.0).cloned();
        for (idx, entry) in entries.iter().enumerate() {
            let property = source_props
                .as_ref()
                .and_then(|props| props.get(idx))
                .and_then(Option::as_ref);
            // A positional `_` skips that component: no binding and no `componentN` call. An
            // implicit name-based `_` is forbidden and also reads nothing. Only an explicit
            // `_ = prop` reads `prop`, so the getter runs, and then discards the value.
            if entry.ignored && !matches!(property, Some(DestructureProperty::Renamed(_))) {
                if matches!(property, Some(DestructureProperty::Implicit(_))) {
                    self.diags.error(
                        entry.name_span,
                        "underscore in name-based destructuring without renaming is forbidden.",
                    );
                }
                continue;
            }
            let name = &entry.name;
            // NAME-BASED entry (`val (newName = sourceProp) = src`): bind to the receiver's
            // `sourceProp` property (a member read), not `componentN`.
            if let Some(property) = property {
                let property_name = property.name();
                let property_receiver = self
                    .flow_intersection_member_receiver(scope, init, property_name)
                    .or_else(|| self.type_parameter_member_receiver(scope, it, property_name))
                    .unwrap_or(it);
                match self.select_property_member(property_receiver, property_name) {
                    Some(member) => {
                        // A `const val` is folded as in an ordinary member read.
                        let compile_time_constant = match self.select_property_read(
                            scope,
                            property_receiver,
                            property_name,
                        ) {
                            Ok(Some(PropertyReadSelection::Member(selected))) => {
                                selected.compile_time_constant
                            }
                            _ => None,
                        };
                        let target = DestructureComponentTarget {
                            operator: Box::new(ResolvedOperatorCall::new(
                                ResolvedCall::Member(member),
                                None,
                            )),
                            compile_time_constant,
                        };
                        let component = target.ret();
                        let t = entry_types
                            .as_ref()
                            .and_then(|types| types.get(idx))
                            .and_then(Option::as_ref)
                            .map(|annotation| {
                                let declared = self.type_ref_ty(scope, annotation);
                                self.expect_assignable(
                                    declared,
                                    component,
                                    annotation.span,
                                    "destructuring initializer",
                                );
                                declared
                            })
                            .unwrap_or(component);
                        self.resolved_destructure_components
                            .insert((s, idx), target);
                        if !entry.ignored {
                            let local = self.declare_local_property(scope, entry, t);
                            if t == component {
                                self.record_enhanced_component(local, init, s, idx, t);
                            }
                            self.record_lexical_declaration(
                                scope,
                                name,
                                super::lexical_bindings::LexicalValueRole::Statement {
                                    declaration: span,
                                    slot: idx as u32,
                                },
                            );
                        }
                    }
                    None => {
                        self.diags.error(
                            span,
                            format!(
                                "krusty: unresolved property '{property_name}' in destructuring"
                            ),
                        );
                        if !entry.ignored {
                            self.declare_local_property(scope, entry, Ty::Error);
                            self.record_lexical_declaration(
                                scope,
                                name,
                                super::lexical_bindings::LexicalValueRole::Statement {
                                    declaration: span,
                                    slot: idx as u32,
                                },
                            );
                        }
                    }
                }
                continue;
            }
            let comp = format!("component{}", idx + 1);
            let component_receiver = self.member_call_receiver_view(scope, init, it, &comp);
            let target = match self.destructure_component_target(
                scope,
                s,
                component_receiver,
                &comp,
                &[],
                span,
            ) {
                Ok(target) => target,
                Err(()) => {
                    self.declare_local_property(scope, entry, Ty::Error);
                    self.record_lexical_declaration(
                        scope,
                        name,
                        super::lexical_bindings::LexicalValueRole::Statement {
                            declaration: span,
                            slot: idx as u32,
                        },
                    );
                    continue;
                }
            };
            match target {
                Some(target) => {
                    let component = target.ret();
                    let t = entry_types
                        .as_ref()
                        .and_then(|types| types.get(idx))
                        .and_then(Option::as_ref)
                        .map(|annotation| {
                            let declared = self.type_ref_ty(scope, annotation);
                            self.expect_assignable(
                                declared,
                                component,
                                annotation.span,
                                "destructuring initializer",
                            );
                            declared
                        })
                        .unwrap_or(component);
                    self.resolved_destructure_components
                        .insert((s, idx), target);
                    let local = self.declare_local_property(scope, entry, t);
                    if t == component {
                        self.record_enhanced_component(local, init, s, idx, t);
                    }
                    self.record_lexical_declaration(
                        scope,
                        name,
                        super::lexical_bindings::LexicalValueRole::Statement {
                            declaration: span,
                            slot: idx as u32,
                        },
                    );
                }
                None => {
                    let rendered =
                        self.diagnostic_type_name(component_receiver, &[component_receiver]);
                    self.diags.report_error(
                        span,
                        crate::diag::NamedMessage {
                            name: crate::diag::names::COMPONENT_FUNCTION_MISSING,
                            message: format!(
                                "Destructuring of type '{rendered}' requires operator function '{comp}()'."
                            ),
                        },
                    );
                    self.declare_local_property(scope, entry, Ty::Error);
                    self.record_lexical_declaration(
                        scope,
                        name,
                        super::lexical_bindings::LexicalValueRole::Statement {
                            declaration: span,
                            slot: idx as u32,
                        },
                    );
                }
            }
        }
        let components = (0..entries.len())
            .filter_map(|entry| self.resolved_destructure_components.get(&(s, entry)))
            .map(|target| (*target.operator.call).clone())
            .collect::<Vec<_>>();
        self.record_unnarrowed_destructure_source(scope, (init, it), &components);
    }

    /// Destructuring entries are local properties with their own stable flow identities, just like
    /// plain, delegated, and `lateinit` local declarations.
    fn declare_local_property(
        &mut self,
        scope: &CheckerScope<'_>,
        entry: &crate::ast::DestructureEntry,
        ty: Ty,
    ) -> u32 {
        let flow_identity = self.declare(scope, &entry.name, ty, entry.mutable);
        self.local_properties.record(flow_identity, entry.mutable);
        self.record_local_variable_declaration(
            scope.frame(),
            &entry.name,
            entry.name_span,
            ty,
            entry.mutable,
        );
        flow_identity
    }

    fn destructure_component_target(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        recv: Ty,
        name: &str,
        params: &[Ty],
        span: Span,
    ) -> Result<Option<DestructureComponentTarget>, ()> {
        if !params.is_empty() {
            return Ok(None);
        }
        Ok(self
            .zero_arg_operator_call(
                scope,
                Some(IncDecSite::Statement(statement)),
                recv,
                name,
                span,
                Some(span),
            )?
            .map(DestructureComponentTarget::call))
    }
}

//! Reified type arguments: kotlinc's `FirReifiedChecker`.
//!
//! A type argument for a `reified` type parameter, or for the type parameter of `kotlin.Array`'s
//! constructor, is materialized at run time, so it must name a runtime-available type. Each
//! offending argument is reported at its explicit type argument, else at the callee name:
//!
//! - a non-reified type parameter (`T` or `T?`), with its own wording inside an array;
//! - `Nothing`, and `Nothing?` until `NullableNothingInReifiedPosition`;
//! - a definitely-non-nullable type written explicitly;
//! - an inferred intersection, a deprecation warning until `ProhibitIntersectionReifiedTypeParameter`.
//!
//! An `Array<…>` argument is checked through its invariant element types. Reached only through a
//! definitely-non-nullable or flexible type, a type parameter or an intersection is a KTLC-399
//! deprecation warning until `ReportReificationProblemsInDnnAndFlexible`.

use super::*;
use crate::types::TyKind;

/// One type argument the call selected at an expression reifies.
struct ReifiedTypeArgument {
    /// Ordinal among the callee's own type parameters.
    ordinal: usize,
    argument: Ty,
    /// The callee's type-parameter identity, naming the parameter an intersection was inferred for.
    formal: String,
    /// Inferred occurrence path retained from the selected source argument.
    provenance: super::intersection_inference::ReifiedArgumentProvenance,
    /// Complete inference fact retained at selected-call commitment. The ordinary argument stays a
    /// denotable `Ty`; diagnostics must not rebuild this from FIR's additional-bound projection.
    intersection: Option<super::intersection_inference::InferredIntersection>,
}

/// Where and how one type argument is checked.
struct ReifiedArgument {
    span: Span,
    /// Applied source spelling of an explicit argument, parallel to its expanded semantic type.
    spelling: Option<crate::spelling::Spelled>,
    provenance: super::intersection_inference::ReifiedArgumentProvenance,
}

/// One finding of the checker, in kotlinc's report order.
enum ReifiedProblem {
    TypeParameter {
        name: &'static str,
        in_array: bool,
        in_dnn_or_flexible: bool,
    },
    ForbiddenSubstitution(String),
    DefinitelyNonNullable,
    Intersection {
        parts: Vec<Ty>,
        in_dnn_or_flexible: bool,
    },
}

/// One occurrence `checkArgumentAndReport` walks: the written spelling, its provenance, and
/// whether the walk is inside an array or a definitely-non-null / flexible type.
struct ReifiedArgumentCheck<'a> {
    spelling: Option<&'a crate::spelling::Spelled>,
    provenance: &'a super::intersection_inference::ReifiedArgumentProvenance,
    argument: Ty,
    intersection: Option<&'a super::intersection_inference::InferredIntersection>,
    in_array: bool,
    in_dnn_or_flexible: bool,
}

impl Checker<'_> {
    /// Check the type arguments `expression`'s selected callee reifies.
    pub(super) fn check_reified_type_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) {
        // With the feature off a collection literal is the compiler's own array construction: it
        // selects no factory whose reified arguments could be checked. With it on, the literal
        // selects an ordinary `of` factory and is checked like any other call.
        if self.discover_anonymous_captures
            || self.is_annotation_array_literal_call(expression)
            || (self.file.language.unsupported_collection_literals.is_some()
                && self.file.collection_literal_calls.contains(&expression.0))
        {
            return;
        }
        let arguments = self.reified_type_arguments(expression);
        if arguments.is_empty() {
            return;
        }
        let explicit = self.file.call_type_args.get(&expression.0);
        let mut findings = Vec::new();
        for reified in arguments {
            let written = explicit.and_then(|references| references.get(reified.ordinal));
            let site = ReifiedArgument {
                span: written.map_or_else(|| self.call_callee_name_span(expression), |r| r.span),
                spelling: written.map(|reference| self.reified_argument_spelling(reference)),
                provenance: written.map_or(reified.provenance, |_| Default::default()),
            };
            // A written argument is the type argument itself. The one derived from the result
            // cannot tell `arrayOfNulls<Nothing>` from `arrayOfNulls<Nothing?>`: both return
            // `Array<Nothing?>`.
            let argument = written
                .and_then(|r| self.resolved_type_tys.get(&(r.span.lo, r.span.hi)).copied())
                .unwrap_or(reified.argument);
            let mut problems = Vec::new();
            self.reified_problems(
                scope,
                ReifiedArgumentCheck {
                    spelling: site.spelling.as_ref(),
                    provenance: &site.provenance,
                    argument,
                    intersection: reified.intersection.as_ref(),
                    in_array: false,
                    in_dnn_or_flexible: false,
                },
                &mut problems,
            );
            findings.push((site.span, reified.formal, problems));
        }
        for (span, formal, problems) in findings {
            for problem in problems {
                self.report_reified_problem(span, &formal, problem);
            }
        }
    }

    /// The type arguments the callee selected at `expression` reifies. A compiler-provided
    /// reference-array creator reifies its element type, the one argument of the `Array` it
    /// returns.
    fn reified_type_arguments(&self, expression: ExprId) -> Vec<ReifiedTypeArgument> {
        if let Some(ExprLowering::CompilerSynthetic(kind)) = self.expr_lowers.get(&expression) {
            let Some(formal) = crate::synthetics::reified_type_parameter(*kind) else {
                return Vec::new();
            };
            let Some(&[element]) = array_type_arguments(self.expr_types[expression.0 as usize])
            else {
                return Vec::new();
            };
            return vec![ReifiedTypeArgument {
                ordinal: 0,
                argument: element,
                formal: formal.to_string(),
                intersection: None,
                provenance: self
                    .resolved_call_arg_slots
                    .get(&expression)
                    .and_then(|arguments| {
                        let mut provenances = arguments
                            .argument_bindings
                            .iter()
                            .map(|argument| argument.single_vararg_element_reified_provenance());
                        let first = provenances.next()?.clone();
                        Some(provenances.fold(first, |known, next| known.meet(next)))
                    })
                    .unwrap_or_default(),
            }];
        }
        let Some(call) = self.selected_generic_calls.get(&expression) else {
            return Vec::new();
        };
        call.reified_parameters
            .clone()
            .into_iter()
            .filter_map(|(ordinal, formal)| {
                let argument = (*call.arguments().get(ordinal)?)?;
                Some(ReifiedTypeArgument {
                    ordinal,
                    argument,
                    formal: formal.to_string(),
                    intersection: call.intersections.get(&ordinal).cloned(),
                    provenance: call
                        .argument_provenance(ordinal)
                        .cloned()
                        .unwrap_or_default(),
                })
            })
            .collect()
    }

    /// Apply the bind-once alias template selected while this explicit type argument was resolved.
    /// The resulting spelling tree follows the expanded semantic type, while each node remembers
    /// whether `T & Any` was written at this call site rather than inherited from an alias RHS.
    fn reified_argument_spelling(&self, reference: &TypeRef) -> crate::spelling::Spelled {
        let argument_spellings = reference
            .targs
            .iter()
            .map(|argument| self.reified_argument_spelling(argument))
            .collect::<Vec<_>>();
        let selected = self
            .selected_type_alias_applications
            .get(&(reference.span.lo, reference.span.hi));
        let args = selected.map_or_else(
            || argument_spellings.clone(),
            |selected| {
                let use_site = reference
                    .targs
                    .iter()
                    .zip(argument_spellings.iter().cloned())
                    .map(|(argument, spelling)| {
                        let semantic = *self
                            .resolved_type_tys
                            .get(&(argument.span.lo, argument.span.hi))
                            .expect(
                                "a selected type-alias argument has a resolved semantic occurrence",
                            );
                        (semantic, spelling)
                    })
                    .collect::<Vec<_>>();
                super::type_spellings::expansion_arg_spellings(
                    Some((
                        &selected.expansion_spelling,
                        &selected.formals,
                        selected.expansion,
                    )),
                    &use_site,
                )
            },
        );
        crate::spelling::Spelled {
            classifier_segment: None,
            definitely_non_null: reference.definitely_non_null(),
            use_site_definitely_non_null: reference.definitely_non_null(),
            alias: None,
            alias_absorbs_nullability: false,
            alias_args: Vec::new(),
            args,
            annotations: Vec::new(),
            expansion_annotations: Vec::new(),
            unsafe_variance: false,
            parameter_name: None,
            flexible_upper_bound: None,
            mutability_upper_bound: None,
            enhanced_nullability: false,
            actualized_expect: false,
        }
    }

    /// kotlinc's `checkArgumentAndReport` over one type argument.
    fn reified_problems(
        &self,
        scope: &CheckerScope<'_>,
        check: ReifiedArgumentCheck<'_>,
        problems: &mut Vec<ReifiedProblem>,
    ) {
        let ReifiedArgumentCheck {
            spelling,
            provenance,
            argument,
            intersection,
            in_array,
            in_dnn_or_flexible,
        } = check;
        let explicitly_dnn = spelling.is_some_and(|spelling| spelling.use_site_definitely_non_null);
        let through_indirect = in_dnn_or_flexible || explicitly_dnn || provenance.is_indirect();
        if explicitly_dnn {
            problems.push(ReifiedProblem::DefinitelyNonNullable);
        }
        if let Some(intersection) = intersection {
            problems.push(ReifiedProblem::Intersection {
                parts: intersection.parts.clone(),
                in_dnn_or_flexible: through_indirect || intersection.through_flexible,
            });
            return;
        }
        if let Some(elements) = array_type_arguments(argument) {
            // A projected element (`out T`, `in T`, `*`) is not materialized.
            for (index, &element) in elements.iter().enumerate() {
                if !matches!(
                    element.kind(),
                    TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_)
                ) {
                    self.reified_problems(
                        scope,
                        ReifiedArgumentCheck {
                            spelling: spelling.map(|spelling| spelling.arg(index)),
                            provenance: provenance.argument(index).unwrap_or(
                                super::intersection_inference::ReifiedArgumentProvenance::NONE,
                            ),
                            argument: element,
                            intersection: None,
                            in_array: true,
                            in_dnn_or_flexible: through_indirect,
                        },
                        problems,
                    );
                }
            }
            return;
        }
        let features = &self.file.language.reified_type_arguments;
        match argument.kind() {
            TyKind::TyParam(name, _) | TyKind::Var(name, _) => {
                if !reified_type_parameter(scope, name.as_str()) {
                    problems.push(ReifiedProblem::TypeParameter {
                        name: name.as_str(),
                        in_array,
                        in_dnn_or_flexible: through_indirect,
                    });
                }
            }
            TyKind::Nullable(inner) if inner.is_ty_param() => {
                if let TyKind::TyParam(name, _) | TyKind::Var(name, _) = inner.kind() {
                    if !reified_type_parameter(scope, name.as_str()) {
                        problems.push(ReifiedProblem::TypeParameter {
                            name: name.as_str(),
                            in_array,
                            in_dnn_or_flexible: through_indirect,
                        });
                    }
                }
            }
            TyKind::DefinitelyNotNull(original) => {
                self.reified_problems(
                    scope,
                    ReifiedArgumentCheck {
                        spelling: None,
                        provenance,
                        argument: original,
                        intersection: None,
                        in_array,
                        in_dnn_or_flexible: true,
                    },
                    problems,
                );
            }
            TyKind::Nothing => {
                problems.push(ReifiedProblem::ForbiddenSubstitution("Nothing".to_string()))
            }
            TyKind::Null | TyKind::Nullable(Ty::Nothing) if !features.nullable_nothing => {
                problems.push(ReifiedProblem::ForbiddenSubstitution(
                    "Nothing?".to_string(),
                ));
            }
            // A capture reads as the type its projection approximates, as kotlinc approximates it
            // before checking the argument. One that names itself in its own bound has no finite
            // approximation, so no runtime type stands for it.
            TyKind::Captured(id, bounds) => {
                if bounds.upper.mentions_capture_id(id) {
                    problems.push(ReifiedProblem::ForbiddenSubstitution(
                        argument.source_name(),
                    ));
                } else {
                    self.reified_problems(
                        scope,
                        ReifiedArgumentCheck {
                            spelling,
                            provenance,
                            argument: argument.approximate_captures(),
                            intersection: None,
                            in_array,
                            in_dnn_or_flexible,
                        },
                        problems,
                    );
                }
            }
            TyKind::Intersection(parts) => problems.push(ReifiedProblem::Intersection {
                parts: parts.to_vec(),
                in_dnn_or_flexible: through_indirect,
            }),
            TyKind::PlatformNullable(lower) => {
                self.reified_problems(
                    scope,
                    ReifiedArgumentCheck {
                        spelling,
                        provenance,
                        argument: lower,
                        intersection: None,
                        in_array,
                        in_dnn_or_flexible: true,
                    },
                    problems,
                );
            }
            _ => {}
        }
    }

    fn report_reified_problem(&mut self, span: Span, formal: &str, problem: ReifiedProblem) {
        let features = self.file.language.reified_type_arguments.clone();
        match problem {
            ReifiedProblem::TypeParameter {
                name,
                in_array,
                in_dnn_or_flexible,
            } => {
                let name = crate::types::type_parameter_source_name(name);
                if in_dnn_or_flexible && !features.report_in_dnn_and_flexible {
                    let message = type_parameter_as_reified(name);
                    let warning = features
                        .report_in_dnn_and_flexible_warning_format
                        .as_ref()
                        .map(|format| format.message(&message));
                    self.report_deprecation_error(
                        span,
                        false,
                        warning.as_deref(),
                        DeprecationNames {
                            error: crate::diag::names::TYPE_PARAMETER_AS_REIFIED,
                            warning:
                                crate::diag::names::TYPE_PARAMETER_AS_REIFIED_DEPRECATION_WARNING,
                        },
                        &message,
                    );
                } else if in_array {
                    self.diags.error_named(
                        span,
                        crate::diag::names::TYPE_PARAMETER_AS_REIFIED_ARRAY_ERROR,
                        format!(
                            "Cannot use '{name}' as reified type parameter, since the array type \
                             parameter is not reified."
                        ),
                    );
                } else {
                    self.diags.error_named(
                        span,
                        crate::diag::names::TYPE_PARAMETER_AS_REIFIED,
                        type_parameter_as_reified(name),
                    );
                }
            }
            ReifiedProblem::ForbiddenSubstitution(rendered) => self.diags.error_named(
                span,
                crate::diag::names::REIFIED_TYPE_FORBIDDEN_SUBSTITUTION,
                format!("Cannot use '{rendered}' as reified type parameter."),
            ),
            ReifiedProblem::DefinitelyNonNullable => self.diags.error_named(
                span,
                crate::diag::names::DEFINITELY_NON_NULLABLE_AS_REIFIED,
                "Cannot use definitely-non-nullable type as a reified type argument.",
            ),
            ReifiedProblem::Intersection {
                parts,
                in_dnn_or_flexible,
            } => {
                let message = intersection_as_reified(formal, &parts);
                if in_dnn_or_flexible && !features.report_in_dnn_and_flexible {
                    let warning = features
                        .report_in_dnn_and_flexible_warning_format
                        .as_ref()
                        .map(|format| format.message(&message));
                    self.report_deprecation_error(
                        span,
                        false,
                        warning.as_deref(),
                        DeprecationNames {
                            error: crate::diag::names::TYPE_INTERSECTION_AS_REIFIED_ERROR,
                            warning: crate::diag::names::TYPE_INTERSECTION_AS_REIFIED_DEPRECATION_WARNING,
                        },
                        &message,
                    );
                } else {
                    let warning = features
                        .prohibit_intersection_warning_format
                        .as_ref()
                        .map(|format| format.message(&message));
                    self.report_deprecation_error(
                        span,
                        features.prohibit_intersection,
                        warning.as_deref(),
                        DeprecationNames {
                            error: crate::diag::names::TYPE_INTERSECTION_AS_REIFIED_ERROR,
                            warning: crate::diag::names::TYPE_INTERSECTION_AS_REIFIED_WARNING,
                        },
                        &message,
                    );
                }
            }
        }
    }
}

/// Whether the type parameter with identity `identity`, in scope here, is `reified`.
fn reified_type_parameter(scope: &CheckerScope<'_>, identity: &str) -> bool {
    for rung in scope.classifier_rungs() {
        let mut found = None;
        rung.own_bindings(Ns::Classifier, |_, binding| {
            if let ScopeBinding::TypeParam { bound, reified, .. } = binding {
                if bound.non_null().ty_param_name() == Some(identity) {
                    found = Some(*reified);
                }
            }
        });
        if let Some(reified) = found {
            return reified;
        }
    }
    false
}

/// The type arguments of a fully expanded `kotlin.Array` type, nullable or not.
fn array_type_arguments(ty: Ty) -> Option<&'static [Ty]> {
    match ty.kind() {
        TyKind::Obj(name, arguments) if name == crate::types::wk::array() => {
            Some(arguments.as_slice())
        }
        TyKind::Nullable(inner) => match inner.kind() {
            TyKind::Obj(name, arguments) if name == crate::types::wk::array() => {
                Some(arguments.as_slice())
            }
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn type_parameter_as_reified(name: &str) -> String {
    format!("Cannot use '{name}' as reified type parameter. Use a class instead.")
}

fn intersection_as_reified(formal: &str, parts: &[Ty]) -> String {
    let formal = crate::types::type_parameter_source_name(formal);
    let parts = parts
        .iter()
        .map(|part| {
            format!(
                "'{}'",
                part.source_name_with_type_parameter_in(parts, &|name| {
                    crate::types::type_parameter_source_name(name).to_string()
                })
            )
        })
        .collect::<Vec<_>>()
        .join(" & ");
    format!(
        "Type argument for reified type parameter '{formal}' was inferred to the intersection of \
         [{parts}]. Reification of an intersection type results in the common supertype being \
         used. This may lead to subtle issues and an explicit type argument is encouraged."
    )
}

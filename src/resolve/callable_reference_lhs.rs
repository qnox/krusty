//! The classifier type named by a callable-reference or class-literal LHS (`Outer<A>.Inner<B>::m`),
//! with the applied type preserved at every nested edge.

use super::expression_qualifiers::QualifierBinding;
use super::*;

/// Which kotlinc message a qualifier with type arguments or `?` on a static reference reports.
#[derive(Clone, Copy)]
pub(super) enum StaticReferenceLhs {
    /// A member of a classifier's static scope (a `companion { … }` member).
    StaticScope,
    /// A member read through the classifier's companion object.
    CompanionObject,
}

struct AppliedCallableRefSegment<'a> {
    expression: ExprId,
    internal: TypeName,
    display_name: &'a str,
    alias: Option<super::classifier_binding::SelectedTypeAlias>,
    bound_outer: Option<Ty>,
}

impl Checker<'_> {
    /// Resolve a bare unbound class-literal receiver through the ordinary type-reference channel,
    /// including parser-owned type arguments. Values remain bound literals and type parameters use
    /// the reified path.
    pub(super) fn class_literal_unbound_ty(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        name: &str,
    ) -> Option<(Ty, bool)> {
        if scope.tparam_contains(name) || self.lookup(scope, name).is_some() {
            return None;
        }
        let explicit_arguments = self
            .file
            .call_type_args
            .get(&expression.0)
            .is_some_and(|arguments| !arguments.is_empty());
        if self.file.language.bare_array_class_literal && !explicit_arguments {
            let internal = self.select_classifier(scope, name).found()?;
            // A parameterless typealias may expand to a fully applied reference-array type. Keep
            // that expansion intact; only the raw classifier selected directly from this scope
            // receives Kotlin's implicit star projection for a bare class literal.
            let source_alias = scope.type_alias(name).is_some()
                || self
                    .scoped_source_alias_identity(scope, name)
                    .and_then(|identity| self.source_alias_expansion(identity))
                    .is_some()
                || self
                    .selected_alias_expansion(name, internal, false)
                    .is_some();
            if Ty::obj_name(internal).is_reference_array() && !source_alias {
                let ty = Ty::obj_args_name(
                    internal,
                    &[Ty::out_projection(Ty::nullable(Ty::obj("kotlin/Any")))],
                );
                return Some((ty, true));
            }
        }
        let reference = TypeRef {
            name: name.to_string(),
            flags: TrFlags::default().with_class_literal_lhs(true),
            arg: None,
            targs: self
                .file
                .call_type_args
                .get(&expression.0)
                .map(|syntax| syntax.arguments.clone())
                .unwrap_or_default(),
            span: self.file.expr_spans[expression.0 as usize],
            fun_params: Box::new([]),
            fun_context_count: 0,
            qualifier_arguments: Default::default(),
        };
        let ty = self.type_ref_ty(scope, &reference);
        if ty == Ty::Error {
            return None;
        }
        // Keep the Kotlin classifier type in semantic results (`KClass<Int>`, not
        // `KClass<java.lang.Integer>`). The backend chooses the boxed JVM class token when it emits
        // the literal; representation must not leak into frontend generic arguments.
        Some((ty, false))
    }

    pub(super) fn validate_class_literal_type_arguments(
        &mut self,
        expression: ExprId,
        target: ExprId,
        ty: Ty,
    ) -> Ty {
        let has_type_arguments = self
            .file
            .call_type_args
            .get(&target.0)
            .is_some_and(|arguments| !arguments.is_empty());
        // Written nullable classifier syntax (`A?::class`) is normalized to `A` by the callable-
        // reference parser. A nullable type here therefore comes from semantic alias expansion
        // (`typealias Maybe<T> = Box<T>?`), which does not denote a class-literal left side.
        if ty.is_nullable() {
            self.diags.error_named(
                self.span(expression),
                crate::diag::names::NULLABLE_TYPE_IN_CLASS_LITERAL_LHS,
                "Type in a class literal cannot be nullable.",
            );
            Ty::Error
        } else if has_type_arguments && !ty.is_reference_array() {
            self.diags.error_named(
                self.span(expression),
                crate::diag::names::CLASS_LITERAL_LHS_NOT_A_CLASS,
                "Only classes are allowed on the left-hand side of a class literal.",
            );
            Ty::Error
        } else {
            ty
        }
    }

    /// Resolve the classifier chain forming a callable-reference LHS and preserve the applied type
    /// at every nested edge. Unlike the general qualifier probe, this understands `::` as an inner
    /// classifier separator, but only while the enclosing callable-reference/class-literal syntax
    /// owns the interpretation.
    ///
    /// The walk records what each written segment bound, for the checks of the qualifier chain.
    pub(super) fn callable_ref_lhs_classifier_type(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        diagnostic_site: ExprId,
    ) -> Result<Option<(TypeName, Ty, bool)>, QualifierError> {
        let mut bound = Vec::new();
        let resolved = self.walk_callable_ref_lhs(scope, expression, diagnostic_site, &mut bound);
        self.record_qualifier_chain(expression, bound);
        resolved
    }

    fn walk_callable_ref_lhs(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        diagnostic_site: ExprId,
        bound: &mut Vec<(ExprId, QualifierBinding, bool)>,
    ) -> Result<Option<(TypeName, Ty, bool)>, QualifierError> {
        let mut segments = Vec::new();
        callable_ref_lhs_classifier_segments(self.file, expression, &mut segments)?;
        let Some((root_expression, root_name)) = segments.first() else {
            return Err(QualifierError::NotANameChain { expression });
        };
        if self.qualifier_root_is_value(scope, root_name) {
            return Ok(None);
        }
        let class_literal = matches!(
            self.file.expr(diagnostic_site),
            Expr::CallableRef { name, .. } if name == "class"
        );

        // Once a segment of the left-hand side writes type arguments, every segment of the
        // applied inner chain must write its own.
        let written = segments
            .iter()
            .any(|(segment, _)| self.has_type_arguments(*segment));
        let mut rejected = false;
        let mut previous: Option<(ExprId, TypeName)> = None;

        let root = self.qualifier_root_step(scope, Some(*root_expression), root_name)?;
        let (mut prefix, root_alias) = (root.resolved, root.alias);
        if let Some(binding) = QualifierBinding::of(prefix) {
            bound.push((*root_expression, binding, root_alias.is_some()));
        }
        let (mut applied_parent, mut final_class_literal_arguments_checked) =
            match (prefix, root_alias) {
                (ResolvedQualifier::Classifier(internal), alias) => {
                    if written && alias.is_none() {
                        previous = Some((*root_expression, internal));
                        rejected = segments.len() == 1
                            && !self.check_reference_lhs_arity(*root_expression, internal);
                    }
                    if rejected {
                        return Ok(Some((internal, Ty::Error, false)));
                    }
                    let (applied, checked) = self.applied_callable_ref_classifier(
                        scope,
                        AppliedCallableRefSegment {
                            expression: *root_expression,
                            internal,
                            display_name: root_name,
                            alias,
                            bound_outer: None,
                        },
                        diagnostic_site,
                        class_literal,
                    );
                    (Some(applied), checked)
                }
                (ResolvedQualifier::Package(_) | ResolvedQualifier::Value, _) => (None, false),
            };

        for (position, (segment_expression, segment)) in segments.iter().enumerate().skip(1) {
            // The ordinary qualifier step continues the chain with the classifier as written: a
            // JDK class a Kotlin classifier maps onto (`java.lang.String`) keeps its own statics.
            // Only the applied type reads the mapped Kotlin declaration.
            let step = self.qualifier_step(prefix, Some(*segment_expression), segment)?;
            let selected_alias = step.alias;
            prefix = step.resolved;
            if let Some(binding) = QualifierBinding::of(prefix) {
                bound.push((*segment_expression, binding, selected_alias.is_some()));
            }
            let (next_applied, checked) = match prefix {
                ResolvedQualifier::Classifier(internal) => {
                    if written && selected_alias.is_none() {
                        rejected = rejected
                            || !self.check_reference_lhs_chain_arity(
                                previous,
                                (*segment_expression, internal),
                                position + 1 == segments.len(),
                            );
                        previous = Some((*segment_expression, internal));
                    }
                    if rejected {
                        return Ok(Some((internal, Ty::Error, false)));
                    }
                    let (applied, checked) = self.applied_callable_ref_classifier(
                        scope,
                        AppliedCallableRefSegment {
                            expression: *segment_expression,
                            internal,
                            display_name: segment,
                            alias: selected_alias,
                            bound_outer: applied_parent,
                        },
                        diagnostic_site,
                        class_literal,
                    );
                    (Some(applied), checked)
                }
                ResolvedQualifier::Package(_) | ResolvedQualifier::Value => (None, false),
            };
            applied_parent = next_applied;
            final_class_literal_arguments_checked = checked;
        }

        match (prefix, applied_parent) {
            (ResolvedQualifier::Classifier(internal), Some(applied)) => Ok(Some((
                internal,
                applied,
                final_class_literal_arguments_checked,
            ))),
            (ResolvedQualifier::Package(_), _) => Err(QualifierError::UnresolvedSegment {
                expression: Some(expression),
                name: segments
                    .last()
                    .map(|(_, name)| name.clone())
                    .unwrap_or_default(),
                segment: None,
            }),
            (ResolvedQualifier::Value, _) => Ok(None),
            (ResolvedQualifier::Classifier(_), None) => unreachable!("classifier has applied type"),
        }
    }

    /// Check `segment` and, when it is an inner class of it, the segment before: the outer one
    /// first, and `segment` itself only as the last one.
    fn check_reference_lhs_chain_arity(
        &mut self,
        outer: Option<(ExprId, TypeName)>,
        (expression, classifier): (ExprId, TypeName),
        last: bool,
    ) -> bool {
        if let Some((outer_expression, outer)) = outer {
            let inner_of_outer = self
                .fed_source()
                .classifier(classifier)
                .is_some_and(|declaration| declaration.outer_instance == Some(outer));
            if inner_of_outer && !self.check_reference_lhs_arity(outer_expression, outer) {
                return false;
            }
        }
        !last || self.check_reference_lhs_arity(expression, classifier)
    }

    fn applied_callable_ref_classifier(
        &mut self,
        scope: &CheckerScope<'_>,
        segment: AppliedCallableRefSegment<'_>,
        diagnostic_site: ExprId,
        class_literal: bool,
    ) -> (Ty, bool) {
        let AppliedCallableRefSegment {
            expression: segment_expression,
            internal,
            display_name,
            alias,
            bound_outer,
        } = segment;
        // The type position reads the Kotlin declaration of a classifier written through its JVM
        // realization (`java.util.Map` is `kotlin.collections.Map` as a type).
        let internal = self.libraries.canonical_source_type_name(internal);
        let arguments = self
            .file
            .call_type_args
            .get(&segment_expression.0)
            .map(|syntax| syntax.arguments.clone())
            .unwrap_or_default();
        let alias_was_applied = alias.is_some();
        let (applied, class_literal_arguments_checked) = if let Some(alias) = alias {
            crate::trace_compiler!(
                "resolve",
                "selected callable-reference typealias identity={:?} target={internal:?}",
                alias.identity,
            );
            if class_literal && !arguments.is_empty() {
                (
                    self.check_class_literal_alias_type_arguments(
                        scope,
                        diagnostic_site,
                        segment_expression,
                        display_name,
                        alias,
                    ),
                    true,
                )
            } else if !class_literal && arguments.is_empty() {
                // An ordinary callable reference on an object typealias does not apply the
                // alias's unused type parameters. It selects the already-normalized object target;
                // only a class literal gives omitted parameters generated star arguments.
                (Ty::obj_name(internal), false)
            } else {
                let alias_arguments = if class_literal && arguments.is_empty() {
                    super::alias_projection::AliasArguments::StarProjected
                } else {
                    super::alias_projection::AliasArguments::Written(&arguments)
                };
                let span = self.file.expr_spans[segment_expression.0 as usize];
                let applied = self.alias_application_ty(
                    scope,
                    alias.formals,
                    alias.expansion,
                    display_name,
                    alias_arguments,
                    span,
                );
                self.report_alias_projection_conflicts(&applied.conflicts, applied.ty);
                (applied.ty, false)
            }
        } else if arguments.is_empty() {
            (Ty::obj_name(internal), false)
        } else {
            let applied = self.classifier_type_with_arguments(scope, internal, &arguments);
            self.check_written_application_bounds(&arguments, applied);
            (applied, false)
        };
        if applied == Ty::Error {
            return (Ty::Error, class_literal_arguments_checked);
        }
        // Alias application has already produced the complete expanded type, including captured
        // arguments of an inner target. Rebuilding that type from this segment and `bound_outer`
        // would discard captures when a package-qualified alias has no syntactic parent classifier.
        if alias_was_applied {
            return (applied, class_literal_arguments_checked);
        }
        let Some(classifier) = self.resolver().classifier(internal) else {
            return (applied, class_literal_arguments_checked);
        };
        if classifier.own_type_parameter_count == classifier.type_params().len() {
            return (applied, class_literal_arguments_checked);
        }

        // A raw inner classifier token/reference (`Outer.Inner::class`) names classifier identity;
        // it does not construct `Inner` and therefore needs neither an enclosing value nor applied
        // outer arguments. Preserve the raw type when every segment is unapplied. An applied parent
        // (`Outer<T>.Inner::class`) still supplies exact captures through the path below.
        if arguments.is_empty() && bound_outer.is_some_and(|outer| outer.type_args().is_empty()) {
            return (applied, class_literal_arguments_checked);
        }

        // `classifier_type_with_arguments` fills captured positions with declaration formals for an
        // unqualified type use. A callable-reference LHS has the actual applied parent in hand, so
        // retain only this segment's own arguments and bind captures from that parent (or from the
        // lexical scope for a root inner/local classifier).
        let own_count = classifier.own_type_parameter_count;
        let own_arguments = applied
            .type_args()
            .iter()
            .copied()
            .take(own_count)
            .collect::<Vec<_>>();
        let own_instance = if own_arguments.is_empty() {
            Ty::obj_name(internal)
        } else {
            Ty::obj_args_name(internal, &own_arguments)
        };
        crate::trace_compiler!(
            "constructor_ref",
            "applied callable-reference classifier={internal:?} segment={segment_expression:?} applied={applied:?} own_instance={own_instance:?} bound_outer={bound_outer:?}",
        );
        (
            self.attach_captured_classifier_arguments(
                scope,
                diagnostic_site,
                internal,
                own_instance,
                bound_outer,
            ),
            class_literal_arguments_checked,
        )
    }

    /// Whether the left-hand side `lhs`, which the walk bound to a package, has no callable named
    /// `name`. kotlinc reports the package used as an expression and still resolves the reference
    /// in the package's callable scope.
    pub(super) fn package_lhs_lacks_callable(&self, lhs: ExprId, name: &str) -> bool {
        match self
            .bound_qualifier_segment(lhs)
            .map(|segment| segment.binding)
        {
            Some(QualifierBinding::Package(package)) => self.package_lacks_callable(package, name),
            _ => false,
        }
    }

    /// Whether the walk bound the left-hand side `lhs` to a package.
    pub(super) fn package_lhs(&self, lhs: ExprId) -> bool {
        matches!(
            self.bound_qualifier_segment(lhs)
                .map(|segment| segment.binding),
            Some(QualifierBinding::Package(_))
        )
    }

    /// The applied type of a classifier callable-reference LHS for a read-only applicability probe:
    /// `Op<Boolean>::and` is resolved against `Op<Boolean>`, not the raw `Op`, so an extension
    /// declared on `Expr<Boolean>` stays applicable. The authoritative check walks the same
    /// segment through [`Self::callable_ref_lhs_classifier_type`]; an inner classifier whose
    /// captures need that walk keeps its raw type here.
    pub(super) fn callable_ref_lhs_probe_type(
        &self,
        scope: &CheckerScope<'_>,
        segment: ExprId,
        classifier: TypeName,
    ) -> Ty {
        let raw = Ty::obj_name(classifier);
        let Some(syntax) = self.file.call_type_args.get(&segment.0) else {
            return raw;
        };
        let Some(declaration) = self.fed_source().classifier(classifier) else {
            return raw;
        };
        if syntax.arguments.is_empty()
            || declaration.own_type_parameter_count != declaration.type_params().len()
        {
            return raw;
        }
        let arguments = syntax
            .arguments
            .iter()
            .enumerate()
            .map(|(index, argument)| {
                let upper_bound = declaration
                    .type_param_bounds
                    .get(index)
                    .and_then(|bounds| bounds.first())
                    .copied()
                    .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
                projected_typeref_argument(
                    argument,
                    self.type_ref_ty_silent(scope, argument),
                    upper_bound,
                )
            })
            .collect::<Vec<_>>();
        Ty::obj_args_name(classifier, &arguments)
    }

    /// kotlinc's `INVALID_QUALIFIER_IN_LHS_OF_CALLABLE_REFERENCE_TO_STATIC_ERROR`: a reference to a
    /// declaration of a classifier's static scope (`Inner::foo` naming a `companion { … }` member)
    /// names the classifier, not a type, so no segment of its LHS may carry type arguments or a
    /// `?` null mark.
    pub(super) fn checked_static_reference_lhs(
        &mut self,
        reference: ExprId,
        lhs: ExprId,
        ty: Ty,
        through: StaticReferenceLhs,
    ) -> Ty {
        let mut segments = Vec::new();
        if callable_ref_lhs_classifier_segments(self.file, lhs, &mut segments).is_ok()
            && (self
                .file
                .nullable_callable_ref_receivers
                .contains(&reference.0)
                || segments
                    .iter()
                    .any(|(segment, _)| self.has_type_arguments(*segment)))
        {
            if let Some(span) = self.file.expr_span(lhs) {
                self.diags.error_named(
                    span,
                    crate::diag::names::INVALID_QUALIFIER_IN_LHS_OF_CALLABLE_REFERENCE_TO_STATIC_ERROR,
                    match through {
                        StaticReferenceLhs::StaticScope => {
                            "qualifiers in left-hand side of callable reference to static cannot \
                             have type arguments or '?'."
                        }
                        StaticReferenceLhs::CompanionObject => {
                            "qualifiers in left-hand side of bound callable reference cannot \
                             have type arguments or '?'."
                        }
                    }
                    .to_string(),
                );
            }
        }
        ty
    }

    pub(super) fn record_companion_receiver(
        &mut self,
        reference: ExprId,
        expression: ExprId,
        companion: TypeName,
        ty: Ty,
    ) {
        if self.file.language.prohibit_static_reference_lhs_qualifiers {
            self.checked_static_reference_lhs(
                reference,
                expression,
                ty,
                StaticReferenceLhs::CompanionObject,
            );
        }
        self.expr_lowers.insert(
            expression,
            ExprLowering::SingletonValue(SingletonValue {
                classifier: companion,
                companion_owner: None,
            }),
        );
        self.set(expression, ty);
    }

    pub(super) fn has_type_arguments(&self, expression: ExprId) -> bool {
        self.file
            .call_type_args
            .get(&expression.0)
            .is_some_and(|arguments| !arguments.is_empty())
    }

    /// Resolve `name` as a nested classifier reachable from callable-reference qualifier `owner`.
    /// A supertype's nested classifier is a member of `owner` only when it is `inner`:
    /// `Derived::Inner` names the inherited inner class, whereas `Derived::Nested` is not a
    /// member of `Derived`.
    pub(super) fn callable_reference_nested_classifier(
        &self,
        owner: TypeName,
        name: &str,
    ) -> crate::symbol_resolver::InheritedNestedClassifier {
        let source = self.fed_source();
        crate::symbol_resolver::inherited_nested_classifier_name(
            name,
            vec![owner],
            |current| {
                crate::symbol_resolver::direct_supertypes(&source, Ty::obj_name(current))
                    .into_iter()
                    .filter_map(Ty::kotlin_class_internal)
                    .collect()
            },
            |candidate| {
                source.classifier(candidate).is_some_and(|classifier| {
                    candidate.nested_owner() == Some(owner) || classifier.outer_instance.is_some()
                })
            },
        )
    }
}

/// The receiver an unbound reference's classifier LHS dispatches on: the applied type, with the
/// builtin value representation of a primitive or `kotlin.String` classifier.
pub(super) fn unbound_ref_receiver_ty(applied: Ty) -> Ty {
    applied.unboxed_primitive().unwrap_or_else(|| {
        if applied
            .obj_internal()
            .is_some_and(|internal| internal.matches("kotlin/String"))
        {
            Ty::String
        } else {
            applied
        }
    })
}

/// A classifier spelling on the left of `::class` / `::member` also admits `::` between inner
/// classifier segments when `ProperSupportOfInnerClassesInCallableReferenceLHS` is enabled:
/// `Outer<A>::Inner<B>::class`. Keep this syntax local to callable-reference ownership; ordinary
/// qualifier probing must continue to reject a callable reference as a dotted name chain.
pub(super) fn callable_ref_lhs_classifier_segments(
    file: &File,
    expression: ExprId,
    out: &mut Vec<(ExprId, String)>,
) -> Result<(), QualifierError> {
    match file.expr(expression) {
        Expr::Name(name) => out.push((expression, name.clone())),
        Expr::Member { receiver, name }
        | Expr::CallableRef {
            receiver: Some(receiver),
            name,
        } => {
            callable_ref_lhs_classifier_segments(file, *receiver, out)?;
            out.push((expression, name.clone()));
        }
        _ => return Err(QualifierError::NotANameChain { expression }),
    }
    Ok(())
}

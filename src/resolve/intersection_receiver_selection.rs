//! Receiver views committed after selection from a semantic intersection.

use super::scope::PathRoot;
use super::*;
use crate::types::TyKind;

/// Kotlin's synthetic intersection override of members of one parameter shape: the constituent
/// declaring the uniquely most specific result, or, without one, the distinct results, which the
/// override's result is the intersection of.
enum IntersectionOverride {
    Specific {
        bound: Ty,
        member: Box<crate::libraries::FunctionInfo>,
        /// The other constituents' results kotlinc types as a captured projection
        /// (`MutableList<*>.get`'s `*`): the override's result is its most specific result
        /// intersected with these.
        captured: Vec<Ty>,
    },
    Intersected(Vec<Ty>),
}

/// The result a member call through an intersection has where it differs from the selected
/// member's: the override's most specific result, or the intersection of its results, of which
/// the selected member's result stays the committed type.
pub(super) enum IntersectionMemberResult {
    /// The overriding constituent `bound` declares `member`, whose result is the override's,
    /// intersected with the `captured` projections the other constituents return.
    Result {
        bound: Ty,
        member: Box<crate::libraries::FunctionInfo>,
        captured: Vec<Ty>,
    },
    Intersection {
        selected: Ty,
        results: Vec<Ty>,
    },
}

/// An indexed `get` selected on a receiver's denotable type, as its intersection override
/// dispatches it: through the overriding constituent's member, else the selected one, with the
/// intersection of the override's results to publish once the call is committed.
pub(super) struct IndexedGetThroughIntersection {
    pub(super) selected: crate::libraries::FunctionInfo,
    pub(super) receiver: Ty,
    pub(super) ret: Ty,
    pub(super) intersection: Option<(Ty, Vec<Ty>)>,
}

impl IndexedGetThroughIntersection {
    pub(super) fn selected(
        selected: crate::libraries::FunctionInfo,
        receiver: Ty,
        ret: Ty,
    ) -> Self {
        Self {
            selected,
            receiver,
            ret,
            intersection: None,
        }
    }
}

impl Checker<'_> {
    /// Project a flow intersection onto the constituent that owns the member being used. Candidate
    /// collection and overload selection remain the resolver's job; this operation only chooses the
    /// receiver view exposed by the proven intersection. When two bounds contribute the same
    /// parameter shape, Kotlin's synthetic intersection override has the covariant result, so the
    /// bound with the uniquely most-specific result is the correct projection regardless of test
    /// order (`A.foo(): Any?`, `B.foo(): String`).
    pub(super) fn flow_intersection_member_receiver(
        &self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
        name: &str,
    ) -> Option<Ty> {
        let path = self.flow_read_path(receiver)?;
        let bounds = self.lookup_intersection_narrowing(scope, &path);
        self.intersection_member_receiver(&bounds, name)
    }

    /// The result of `selected` called through a flow intersection. kotlinc's intersection
    /// override returns the most specific result among the constituents' members of the same
    /// shape, whichever constituent dispatches the call: on `Option<Pair<A, B>> & Some<*>`,
    /// `get()` dispatches through `Some<*>` but returns `Pair<A, B>`, not `Some<*>`'s `Any?`.
    /// The same override types a bare call through a smart-cast `this`. `None` without such an
    /// override, or when its result is the selected one.
    pub(super) fn flow_intersection_member_result(
        &self,
        scope: &CheckerScope<'_>,
        rung: &MemberCallTowerRung,
        selected: &crate::libraries::FunctionInfo,
        expected: Option<Ty>,
    ) -> Option<IntersectionMemberResult> {
        let bounds = match (rung.explicit_receiver, rung.receiver) {
            (Some(receiver), _) => self.explicit_receiver_intersection(scope, receiver),
            (None, Some(receiver)) => self.lookup_intersection_narrowing(
                scope,
                &NarrowPath::root_only(PathRoot::Receiver(receiver.identity)),
            ),
            (None, None) => return None,
        };
        self.intersection_member_result(&bounds, selected, expected)
    }

    /// [`Self::flow_intersection_member_result`] for the indexed `get` the explicit receiver
    /// `receiver`, read at `at`, selected; `ret` is the selected member's result.
    pub(super) fn indexed_get_through_intersection(
        &mut self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
        selected: crate::libraries::FunctionInfo,
        at: Ty,
        ret: Ty,
    ) -> IndexedGetThroughIntersection {
        let bounds = self.explicit_receiver_intersection(scope, receiver);
        // A member the subscript selected through the intersection is dispatched through the
        // constituent that declares it; an extension keeps the intersection it applies to.
        let at = match declaring_constituent(&bounds, &selected)
            .or_else(|| self.exposing_constituent(&bounds, &selected))
            .filter(|_| selected.kind == crate::libraries::FnKind::Member)
        {
            Some(declaring) => self.project_receiver_view(receiver, declaring),
            None => at,
        };
        match self.intersection_member_result(&bounds, &selected, None) {
            Some(IntersectionMemberResult::Result {
                bound,
                member,
                captured,
            }) => {
                let receiver = self.project_receiver_view(receiver, bound);
                IndexedGetThroughIntersection {
                    ret: member.callable.ret,
                    intersection: (!captured.is_empty()).then_some((member.callable.ret, captured)),
                    selected: *member,
                    receiver,
                }
            }
            Some(IntersectionMemberResult::Intersection {
                selected: committed,
                results,
            }) => IndexedGetThroughIntersection {
                selected,
                receiver: at,
                ret,
                intersection: Some((committed, results)),
            },
            None => IndexedGetThroughIntersection::selected(selected, at, ret),
        }
    }

    /// The one constituent whose own member scope exposes the `selected` declaration: a class
    /// constituent inheriting a member that no constituent names as its owner.
    fn exposing_constituent(
        &self,
        bounds: &[Ty],
        selected: &crate::libraries::FunctionInfo,
    ) -> Option<Ty> {
        let mut exposing = bounds.iter().copied().filter(|&bound| {
            self.stable_receiver_callables(bound, &selected.callable.name)
                .functions()
                .iter()
                .any(|candidate| {
                    candidate.kind == crate::libraries::FnKind::Member
                        && crate::symbol_resolver::same_callable_declaration(candidate, selected)
                })
        });
        let only = exposing.next()?;
        exposing.next().is_none().then_some(only)
    }

    /// The incomparable types a smart cast proved for the value `read` reads; nothing for a
    /// computed value, whose own inferred type is all it has.
    pub(super) fn smart_cast_intersection(
        &self,
        scope: &CheckerScope<'_>,
        read: ExprId,
    ) -> Vec<Ty> {
        self.flow_read_path(read)
            .map(|path| self.lookup_intersection_narrowing(scope, &path))
            .unwrap_or_default()
    }

    /// The constituents of the intersection `receiver` is known to have: its own inferred
    /// intersection, else the incomparable types a smart cast proved for its access path.
    pub(super) fn explicit_receiver_intersection(
        &self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
    ) -> Vec<Ty> {
        let inferred = self.inferred_expression_intersection(receiver);
        if inferred.len() > 1 {
            return inferred;
        }
        self.smart_cast_intersection(scope, receiver)
    }

    fn intersection_member_result(
        &self,
        bounds: &[Ty],
        selected: &crate::libraries::FunctionInfo,
        expected: Option<Ty>,
    ) -> Option<IntersectionMemberResult> {
        // A member's own type arguments are inferred at the call and already applied to the
        // selected result; the constituents' members carry only their receiver's substitution.
        if bounds.len() < 2
            || selected
                .generic_sig
                .as_ref()
                .is_some_and(|signature| !signature.formals.is_empty())
        {
            return None;
        }
        // Only a selected member is overridden through the intersection, and only by the members
        // of its own parameter shape; an extension keeps its own result.
        if selected.kind != crate::libraries::FnKind::Member {
            return None;
        }
        let families = self
            .intersection_member_families(bounds, &selected.callable.name)
            .into_iter()
            .map(|(bound, mut members)| {
                members.retain(|member| {
                    member.semantic_params() == selected.semantic_params()
                        && member.context_count == selected.context_count
                });
                (bound, members)
            })
            .filter(|(_, members)| !members.is_empty())
            .collect::<Vec<_>>();
        match self.intersection_override(&families)? {
            IntersectionOverride::Specific {
                bound,
                member,
                captured,
            } => {
                let result = member.callable.ret;
                // kotlinc completes a call that must satisfy a proper expected type apart from
                // the builder's variables, so the override's result no longer carries them.
                if self.postponed_call_mentions(result)
                    && expected.is_some_and(|expected| !self.postponed_call_mentions(expected))
                {
                    return None;
                }
                if result != selected.callable.ret {
                    Some(IntersectionMemberResult::Result {
                        bound,
                        member,
                        captured,
                    })
                } else {
                    (!captured.is_empty()).then(|| IntersectionMemberResult::Intersection {
                        selected: result,
                        results: captured,
                    })
                }
            }
            IntersectionOverride::Intersected(results) => results
                .contains(&selected.callable.ret)
                .then_some(IntersectionMemberResult::Intersection {
                    selected: selected.callable.ret,
                    results,
                }),
        }
    }

    /// The element a `for` loop over `iterable` reads where its iterator protocol runs through
    /// `iterable`'s intersection: `iterator()`'s intersection override, then `next()`'s over the
    /// iterator types that override's results form.
    pub(super) fn intersection_iteration_element(
        &self,
        scope: &CheckerScope<'_>,
        iterable: ExprId,
    ) -> Option<Ty> {
        let bounds = self.explicit_receiver_intersection(scope, iterable);
        let iterators = self.intersection_override_results(&bounds, "iterator")?;
        match self
            .intersection_override_results(&iterators, "next")?
            .as_slice()
        {
            [element] => Some(*element),
            _ => None,
        }
    }

    /// The results of the zero-argument members named `name` that `bounds`' intersection
    /// overrides: its most specific result alone, or every distinct result.
    fn intersection_override_results(&self, bounds: &[Ty], name: &str) -> Option<Vec<Ty>> {
        if bounds.len() < 2 {
            return None;
        }
        let families = self.intersection_member_families(bounds, name);
        Some(match self.intersection_override(&families)? {
            IntersectionOverride::Specific { member, .. } => vec![member.callable.ret],
            IntersectionOverride::Intersected(results) => results,
        })
    }

    /// Publish the intersection an intersection override's results form as the inferred
    /// intersection of the call `call`, whose committed type is the selected member's result.
    pub(super) fn record_intersection_member_result(
        &mut self,
        call: ExprId,
        selected: Ty,
        results: Vec<Ty>,
    ) {
        let mut parts = vec![selected];
        parts.extend(results.into_iter().filter(|result| *result != selected));
        self.intersection_override_calls.insert(call);
        self.inferred_expression_intersections.insert(
            call,
            super::intersection_inference::InferredIntersection {
                selected_result: selected,
                parts,
                through_flexible: false,
            },
        );
    }

    /// The semantic intersection candidate collection sees for `receiver`: the expression's own
    /// inferred intersection, else the incomparable constituents a smart cast proved for its
    /// access path, so an extension declared on any one constituent applies (`Msg.toChain()` on a
    /// value proved to be `Msg` and `Iterable<*>`) instead of only the narrowed read type's.
    /// The expression keeps its denotable/physical type in its own slot; the selected declaration
    /// records any required receiver conversion.
    pub(super) fn receiver_intersection_view(
        &self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
    ) -> Option<Ty> {
        let inferred = self.inferred_expression_intersection(receiver);
        if inferred.len() > 1 {
            return Some(Ty::intersection(&inferred));
        }
        let path = self.flow_read_path(receiver)?;
        let proven = self.lookup_intersection_narrowing(scope, &path);
        (proven.len() > 1).then(|| Ty::intersection(&proven))
    }

    /// Keep a read's intersection while its checking scope is still available. A short-circuit
    /// operand can read under facts that no longer hold where the enclosing condition is analyzed.
    pub(super) fn record_checked_read_intersection(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) {
        if !self.file.language.strict_equality {
            return;
        }
        let view = self.receiver_intersection_view(scope, expression);
        if let Some(view) = view {
            self.checked_read_intersections.insert(expression, view);
        } else {
            self.checked_read_intersections.remove(&expression);
        }
    }

    /// Project a flow intersection onto the constituent that supplies the selected property facet.
    /// A write requires a setter on that constituent; a read accepts the ordinary getter facet.
    pub(super) fn flow_intersection_property_receiver(
        &self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
        name: &str,
        write: bool,
    ) -> Option<Ty> {
        let path = self.flow_read_path(receiver)?;
        let bounds = self.lookup_intersection_narrowing(scope, &path);
        self.intersection_property_receiver(&bounds, name, write, false)
    }

    /// The receiver view of a bare property `name` read through an implicit receiver whose flow
    /// type is an intersection (`this is B` on an incomparable declaration): the same projection
    /// an explicit receiver's flow intersection gets, so checked FIR casts `this` to the
    /// constituent that owns the selected property.
    pub(super) fn implicit_intersection_property_view(
        &self,
        receiver: ImplicitReceiver,
        name: &str,
    ) -> ImplicitReceiver {
        self.implicit_intersection_view(receiver, |bounds| {
            self.intersection_property_receiver(bounds, name, false, false)
        })
    }

    /// [`Self::implicit_intersection_property_view`] for a bare call of the member `name`.
    pub(super) fn implicit_intersection_call_view(
        &self,
        receiver: ImplicitReceiver,
        name: &str,
    ) -> ImplicitReceiver {
        self.implicit_intersection_view(receiver, |bounds| {
            self.intersection_member_receiver(bounds, name)
        })
    }

    /// A nullable intersection stays whole: a bare member through it is an unsafe call.
    fn implicit_intersection_view(
        &self,
        receiver: ImplicitReceiver,
        project: impl FnOnce(&[Ty]) -> Option<Ty>,
    ) -> ImplicitReceiver {
        if receiver.ty.is_nullable() {
            return receiver;
        }
        let TyKind::Intersection(bounds) = receiver.ty.kind() else {
            return receiver;
        };
        project(bounds.as_slice()).map_or(receiver, |ty| ImplicitReceiver { ty, ..receiver })
    }

    /// The path whose flow type `receiver` reads. A cast `(x as T)` denotes `x`'s path, but its
    /// value has the cast's target type, never the flow intersection proven for `x`.
    pub(super) fn flow_read_path(&self, receiver: ExprId) -> Option<NarrowPath> {
        if matches!(self.file.expr(receiver), Expr::As { .. }) {
            return None;
        }
        self.expr_access_path(receiver)
    }

    /// Select a property fake override inherited through several direct semantic supertypes. The
    /// nominal receiver remains the runtime value; checked FIR carries the chosen supertype view.
    pub(super) fn nominal_intersection_property_receiver(
        &self,
        receiver: Ty,
        name: &str,
        write: bool,
    ) -> Option<Ty> {
        let source = self.fed_source();
        // A nominal declaration is already Kotlin's selected override. Projecting it onto one of
        // its direct supertypes discards a covariant result (`B.result: String` would become
        // `A.result: Any`). Only a classifier with no usable declaration of its own needs the
        // synthetic intersection/fake-override selection below.
        let has_declared_facet =
            crate::symbol_resolver::declared_member_callables(&source, receiver, name)
                .properties()
                .iter()
                .any(|property| {
                    property.kind == crate::libraries::PropKind::Member
                        && property.receiver_rank == 0
                        && (!write || property.setter.is_some())
                });
        if has_declared_facet {
            return None;
        }
        let bounds = crate::symbol_resolver::direct_supertypes(&source, receiver);
        // A fake override may combine a getter inherited from one direct supertype with the sole
        // compatible setter inherited from another (`A.val x` plus `B.var x`). For a write, the
        // setter-owning constituent is the semantic receiver view even though it is the only
        // writable contributor.
        if write {
            return self.intersection_property_receiver(&bounds, name, true, true);
        }
        // A single property-bearing parent is ordinary inheritance, not an intersection. Keep the
        // nominal receiver so nearer accessor overrides can refine a provider-derived property.
        let resolver = self.resolver();
        let contributors = bounds
            .iter()
            .filter(|&&bound| bound_property(&resolver, bound, name, true).is_some())
            .count();
        if contributors < 2 {
            return None;
        }
        self.intersection_property_receiver(&bounds, name, write, true)
    }

    /// Project a type-parameter receiver onto the constituent of its declared intersection that
    /// owns the selected member. Checked FIR sees the concrete view whose dispatch target was
    /// selected, including the cast needed for a member declared only on a later bound.
    pub(super) fn type_parameter_member_receiver(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Ty,
        name: &str,
    ) -> Option<Ty> {
        let primary = receiver.non_null().ty_param_bound()?;
        let mut bounds = vec![primary];
        bounds.extend(self.semantic_tparam_extra_bounds(scope, receiver));
        self.intersection_member_receiver(&bounds, name)
    }

    /// The constituent that exposes the exact declaration selected from an inferred intersection.
    /// Candidate collection must see the complete intersection first: projecting by spelling can
    /// discard overloads or choose the wrong fake override. Once overload selection has committed
    /// one stable declaration, a unique constituent carrying that declaration is the receiver view
    /// checked FIR records for its dispatch conversion.
    pub(super) fn selected_intersection_member_receiver(
        &self,
        receiver: Ty,
        selected: &crate::libraries::FunctionInfo,
    ) -> Option<Ty> {
        let TyKind::Intersection(bounds) = receiver.non_null().kind() else {
            return None;
        };
        let matching = bounds
            .iter()
            .copied()
            .filter(|bound| {
                self.stable_receiver_callables(*bound, &selected.callable.name)
                    .functions()
                    .iter()
                    .filter(|candidate| candidate.kind == crate::libraries::FnKind::Member)
                    .any(|candidate| {
                        crate::symbol_resolver::same_callable_declaration(candidate, selected)
                    })
            })
            .collect::<Vec<_>>();
        match matching.as_slice() {
            [bound] => Some(*bound),
            // Several constituents expose one declaration (`W : X` inherits `X.foo`): kotlinc
            // dispatches through the constituent that declares it.
            [_, _, ..] if declaring_constituent(&matching, selected).is_some() => {
                declaring_constituent(&matching, selected)
            }
            // A synthetic intersection override can own the selected candidate even though the
            // declaration identity exposed by an individual constituent differs. Selection has
            // already committed at this point; use the complete candidate families only to recover
            // the unique concrete receiver view, never to repeat overload selection.
            _ => self.intersection_member_receiver(bounds.as_slice(), &selected.callable.name),
        }
    }

    fn intersection_member_receiver(&self, bounds: &[Ty], name: &str) -> Option<Ty> {
        if bounds.len() < 2 {
            return None;
        }
        let member_families = self.intersection_member_families(bounds, name);
        if let [(bound, _)] = member_families.as_slice() {
            return Some(*bound);
        }
        if let Some(overriding) =
            self.overriding_constituent(member_families.iter().map(|(bound, _)| *bound))
        {
            return Some(overriding);
        }
        if let Some(IntersectionOverride::Specific { bound, .. }) =
            self.intersection_override(&member_families)
        {
            return Some(bound);
        }

        self.intersection_property_receiver(bounds, name, false, false)
    }

    /// The member functions `name` each constituent of `bounds` declares, for the constituents
    /// that declare any.
    fn intersection_member_families(
        &self,
        bounds: &[Ty],
        name: &str,
    ) -> Vec<(Ty, Vec<crate::libraries::FunctionInfo>)> {
        bounds
            .iter()
            .copied()
            .map(|bound| {
                let members = self
                    .stable_receiver_callables(bound, name)
                    .functions()
                    .iter()
                    .filter(|candidate| candidate.kind == crate::libraries::FnKind::Member)
                    .cloned()
                    .collect::<Vec<_>>();
                (bound, members)
            })
            .filter(|(_, members)| !members.is_empty())
            .collect()
    }

    /// Kotlin's synthetic intersection override over member families: when at least two
    /// constituents each declare exactly one member of the same parameter shape, the override has
    /// the uniquely most specific result, declared by one constituent, or else the intersection of
    /// the distinct results.
    fn intersection_override(
        &self,
        families: &[(Ty, Vec<crate::libraries::FunctionInfo>)],
    ) -> Option<IntersectionOverride> {
        let single = families
            .iter()
            .filter_map(|(bound, members)| match members.as_slice() {
                [member] => Some((*bound, member)),
                _ => None,
            })
            .collect::<Vec<_>>();
        if single.len() != families.len() || single.len() < 2 {
            return None;
        }
        let same_parameters = single.windows(2).all(|pair| {
            pair[0].1.semantic_params() == pair[1].1.semantic_params()
                && pair[0].1.context_count == pair[1].1.context_count
        });
        if !same_parameters {
            return None;
        }
        let context = crate::assignable::TyCtx::new();
        let winners = single
            .iter()
            .filter(|(_, candidate)| {
                single.iter().all(|(_, other)| {
                    crate::assignable::is_subtype(
                        &context,
                        self,
                        candidate.callable.ret,
                        other.callable.ret,
                    )
                })
            })
            .collect::<Vec<_>>();
        Some(match winners.as_slice() {
            [(bound, member)] => IntersectionOverride::Specific {
                bound: *bound,
                member: Box::new((*member).clone()),
                captured: single
                    .iter()
                    .filter(|(other, candidate)| {
                        candidate.callable.ret != member.callable.ret
                            && self.returns_captured_projection(*other, candidate)
                    })
                    .map(|(_, candidate)| candidate.callable.ret)
                    .collect(),
            },
            _ => {
                let mut results = Vec::with_capacity(single.len());
                for (_, member) in &single {
                    if !results.contains(&member.callable.ret) {
                        results.push(member.callable.ret);
                    }
                }
                IntersectionOverride::Intersected(results)
            }
        })
    }

    /// Whether `member`, called through the constituent `bound`, returns its declaring
    /// classifier's type parameter at an argument `bound` projects: `MutableList<*>.get`, whose
    /// result kotlinc types as the captured `*`, not its approximation `Any?`.
    fn returns_captured_projection(
        &self,
        bound: Ty,
        member: &crate::libraries::FunctionInfo,
    ) -> bool {
        let Some(declared) = member.callable.declared_ret else {
            return false;
        };
        let TyKind::TyParam(parameter, _) = declared.non_null().kind() else {
            return false;
        };
        let Some(crate::types::SemanticCallableOwner::Classifier(owner)) =
            member.callable.declaration_owner
        else {
            return false;
        };
        let source = self.fed_source();
        let Some(classifier) = crate::symbol_source::SymbolSource::classifier(&source, owner)
        else {
            return false;
        };
        let Some(ordinal) = classifier
            .type_params()
            .iter()
            .position(|declared| declared.as_str() == parameter.as_str())
        else {
            return false;
        };
        let declaring = Ty::obj_args_name(
            owner,
            &classifier
                .type_params()
                .iter()
                .map(|parameter| Ty::ty_param(parameter, Ty::nullable(Ty::obj("kotlin/Any"))))
                .collect::<Vec<_>>(),
        );
        let applied = crate::symbol_resolver::ReceiverMro::new(&source, bound)
            .binding_receiver(&source, declaring);
        matches!(
            applied.map(|applied| applied.non_null().kind()),
            Some(TyKind::Obj(_, arguments)) if arguments.get(ordinal).is_some_and(|argument| matches!(
                argument.kind(),
                TyKind::StarProjection(_) | TyKind::OutProjection(_)
            ))
        )
    }

    /// Select the concrete receiver view for a synthetic intersection property. Equivalent fake
    /// overrides may occur on several incomparable bounds; after covariant-result filtering,
    /// concrete declarations take precedence over abstract ones before stable bound order breaks
    /// any remaining semantic tie.
    fn intersection_property_receiver(
        &self,
        bounds: &[Ty],
        name: &str,
        write: bool,
        inherited_only: bool,
    ) -> Option<Ty> {
        if bounds.len() < 2 {
            return None;
        }
        let resolver = self.resolver();
        let properties = bounds
            .iter()
            .copied()
            .filter_map(|bound| {
                let property = bound_property(&resolver, bound, name, inherited_only)?;
                if write
                    && !property
                        .property
                        .as_ref()
                        .is_some_and(|property| property.setter.is_some())
                {
                    return None;
                }
                let concrete = property
                    .property
                    .as_ref()
                    .is_some_and(|property| !property.getter.is_abstract);
                Some((bound, property.ty, concrete))
            })
            .collect::<Vec<_>>();
        if let [(bound, _, _)] = properties.as_slice() {
            return Some(*bound);
        }
        if let Some(overriding) =
            self.overriding_constituent(properties.iter().map(|(bound, _, _)| *bound))
        {
            return Some(overriding);
        }
        let context = crate::assignable::TyCtx::new();
        let winners = properties
            .iter()
            .filter(|(_, candidate, _)| {
                properties.iter().all(|(_, other, _)| {
                    crate::assignable::is_subtype(&context, self, *candidate, *other)
                })
            })
            .collect::<Vec<_>>();
        match winners.as_slice() {
            [winner] => Some(winner.0),
            _ if winners.windows(2).all(|pair| pair[0].1 == pair[1].1) => {
                let has_concrete = winners.iter().any(|(_, _, concrete)| *concrete);
                winners
                    .into_iter()
                    .filter(|(_, _, concrete)| !has_concrete || *concrete)
                    .map(|(bound, _, _)| *bound)
                    .min_by_key(|bound| bound.source_name())
            }
            _ => None,
        }
    }

    /// The constituent whose classifier inherits every other contributor of a member. The member
    /// is then one declaration overridden down the class hierarchy (`Source<T>.value` beside
    /// `IntBox.value`, `Buildee<T>.getTypeVariable()` beside its fake override in
    /// `DerivedBuildee<*>`), and kotlinc dispatches it through that overriding constituent
    /// whatever the results' type arguments.
    fn overriding_constituent(&self, contributors: impl Iterator<Item = Ty> + Clone) -> Option<Ty> {
        let mut overriding = contributors.clone().filter(|bound| {
            contributors.clone().all(|other| {
                other == *bound
                    || crate::assignable::applied_supertype(
                        self,
                        bound.non_null(),
                        other.non_null(),
                    )
                    .is_some()
            })
        });
        let found = overriding.next()?;
        overriding.next().is_none().then_some(found)
    }
}

/// The one constituent of `matching` that is the class declaring the `selected` member.
fn declaring_constituent(matching: &[Ty], selected: &crate::libraries::FunctionInfo) -> Option<Ty> {
    let declaring = selected
        .callable
        .declaration_owner
        .map_or(selected.callable.owner, |owner| owner.name());
    let mut declared = matching
        .iter()
        .copied()
        .filter(|bound| matches!(bound.kind(), TyKind::Obj(class, _) if class == declaring));
    let only = declared.next()?;
    declared.next().is_none().then_some(only)
}

fn bound_property(
    resolver: &crate::symbol_resolver::SymbolResolver<'_>,
    bound: Ty,
    name: &str,
    inherited_only: bool,
) -> Option<crate::symbol_resolver::SelectedMemberProperty> {
    if inherited_only {
        resolver.select_member_property_applicable_where(bound, name, |property| {
            (property.context_count == 0
                && crate::symbol_resolver::member_is_inheritable(property.visibility))
            .then_some((true, 0))
        })
    } else {
        resolver.select_member_property(bound, name)
    }
}

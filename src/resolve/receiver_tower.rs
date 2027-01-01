//! The checker receiver tower and recorded receiver reconstruction for isolated class bodies.

use super::*;

/// Stable identity for a semantic receiver supplied by the checker's `this`-label stack rather
/// than by a live lexical [`CheckerScope`] rung. The label index is preserved while a nested/local
/// classifier is checked, whereas its nearest-first receiver depth changes when the new class adds
/// its own `this`. Capture discovery snapshots use counts across exactly that nested check, so this
/// identity follows the same runtime receiver without comparing its type, label spelling, or shifted
/// depth. Real scope identities use an address in the first component and cannot collide with the
/// reserved sentinel.
pub(super) fn receiver_label_identity(index: usize) -> (usize, usize) {
    (usize::MAX, index)
}

/// The constructor whose header is being checked, while the instance it initializes cannot be
/// read.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ConstructorHeader {
    /// Supertype arguments, interface delegate values and primary parameter defaults.
    Primary,
    /// `this(…)`/`super(…)` arguments and parameter defaults of a secondary constructor.
    Secondary,
}

impl Checker<'_> {
    /// Check a constructor header of kind `header`, where the instance is not readable yet.
    pub(super) fn with_this_unavailable<R>(
        &mut self,
        header: ConstructorHeader,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let previous = self.this_unavailable.replace(header);
        let result = f(self);
        self.this_unavailable = previous;
        result
    }
}

/// `-ImprovedResolutionInSecondaryConstructors` keeps the class under construction first in a
/// secondary constructor's header. A primary constructor's header ranks it last either way.
fn binds_unavailable_member_first(checker: &Checker<'_>) -> bool {
    checker.file.language.legacy_constructor_header_resolution
        && checker.this_unavailable == Some(ConstructorHeader::Secondary)
}

/// The identity of the class rung a constructor header may not read yet, when the checker is
/// inside one.
fn unavailable_dispatch_receiver(
    checker: &Checker<'_>,
    scope: &CheckerScope<'_>,
) -> Option<(usize, usize)> {
    if checker.this_unavailable.is_none()
        || checker.static_companion_this.is_some()
        || checker.static_singleton_this.is_some()
        || !checker.this_labels.iter().any(|(_, _, class, _)| *class)
    {
        return None;
    }
    Some(
        scope
            .innermost_class_receiver_identity()
            .expect("an unavailable class receiver must have a class scope rung"),
    )
}

/// The declared type of the class rung with `identity`.
fn unavailable_rung_ty(scope: &CheckerScope<'_>, identity: (usize, usize)) -> Option<Ty> {
    scope
        .implicit_receivers_with_declarations()
        .into_iter()
        .find_map(|(ty, _, candidate, _)| (candidate == identity).then_some(ty))
}

/// Whether a lexical dispatch-property binding belongs to the class rung a constructor header may
/// not read yet.
pub(super) fn is_unavailable_dispatch_property(
    checker: &Checker<'_>,
    scope: &CheckerScope<'_>,
    origin: ReceiverFnValueOrigin,
) -> bool {
    let ReceiverFnValueOrigin::DispatchProperty {
        receiver_identity, ..
    } = origin
    else {
        return false;
    };
    !binds_unavailable_member_first(checker)
        && unavailable_dispatch_receiver(checker, scope) == Some(receiver_identity)
}

/// The class rung a constructor header may not read yet is the last candidate of a name read: an
/// applicable candidate from any other rung wins, and only when none is left does the selection
/// land here and report `INSTANCE_ACCESS_BEFORE_SUPER_CALL`.
pub(super) fn read_unavailable_receiver_name(
    checker: &mut Checker<'_>,
    scope: &CheckerScope<'_>,
    expression: ExprId,
    name: &str,
    unavailable: &[ImplicitReceiver],
) -> Option<Ty> {
    unavailable.iter().copied().find_map(|receiver| {
        let ty = checker.read_implicit_receiver_name(scope, expression, name, receiver)?;
        checker.mark_implicit_receiver_selection(expression, receiver);
        Some(ty)
    })
}

/// Type and receiver of an unqualified `this`.
///
/// A smart-cast narrowing (`this != null` in a nullable-prim-receiver extension) declares a
/// `"this"` scope entry; it wins over the declared receiver type. `this` is otherwise never a
/// scope local.
///
/// The instance under construction is not a legal `this` in its own constructor header. When an
/// enclosing instance is already available — the class around an anonymous object, or the outer
/// class of an inner class — unqualified `this` names that instance. A header with no enclosing
/// instance keeps the uninitialized-`this` diagnostic.
pub(super) fn unqualified_this(
    checker: &mut Checker<'_>,
    scope: &CheckerScope<'_>,
    expression: ExprId,
) -> (Ty, Option<ImplicitReceiver>) {
    let receivers = checker.implicit_receivers(scope);
    if let Some(local) = checker.lookup(scope, "this").filter(|local| {
        !matches!(
            local.origin,
            ReceiverFnValueOrigin::DispatchProperty { .. } | ReceiverFnValueOrigin::ClassStorage(_)
        )
    }) {
        return (local.ty, receivers.into_iter().next());
    }
    let Some(ty) = scope.this_ty() else {
        checker.diags.error(
            checker.span(expression),
            "'this' is not defined in this context.".to_string(),
        );
        return (Ty::Error, None);
    };
    if checker.this_unavailable.is_some()
        && checker.static_companion_this.is_none()
        && checker.static_singleton_this.is_none()
        && checker
            .this_labels
            .last()
            .is_some_and(|(_, receiver, is_class, _)| *is_class && *receiver == ty)
    {
        return match receivers
            .into_iter()
            .find(|receiver| receiver.receiver_depth != usize::MAX && !receiver.unavailable)
        {
            Some(receiver) => (receiver.ty, Some(receiver)),
            None => {
                checker.diags.report_error(
                    checker.span(expression),
                    crate::diagnostic_wording::instance_access_before_super_call(),
                );
                (Ty::Error, None)
            }
        };
    }
    if let Some(instance) = checker
        .static_singleton_this
        .as_ref()
        .filter(|instance| ty == Ty::obj_name(instance.classifier))
    {
        checker
            .expr_lowers
            .insert(expression, ExprLowering::SingletonValue(instance.clone()));
    } else if let Some(instance) = checker
        .static_companion_this
        .as_ref()
        .filter(|instance| ty == Ty::obj_name(instance.companion))
    {
        checker.expr_lowers.insert(
            expression,
            ExprLowering::SingletonValue(SingletonValue {
                classifier: instance.companion,
                companion_owner: None,
            }),
        );
    }
    (ty, receivers.into_iter().next())
}

/// kotlinc's UNSAFE_CALL for a bare member of a nullable implicit receiver: the name is not found
/// on the receiver as written, but the member exists on its non-null view. Ordinary lexical values
/// and available receivers must have had their turn before this probe.
pub(super) fn reject_unsafe_implicit_receiver_member(
    checker: &mut Checker<'_>,
    scope: &CheckerScope<'_>,
    expression: ExprId,
    name: &str,
) -> bool {
    let nullable_receiver = checker
        .implicit_receivers(scope)
        .into_iter()
        .find_map(|receiver| {
            let non_null = receiver.ty.non_null().definitely_non_null();
            (crate::assignable::can_be_null(checker, receiver.ty)
                && matches!(
                    checker.select_property_read(scope, non_null, name),
                    Ok(Some(PropertyReadSelection::Member(_)))
                ))
            .then_some(receiver.ty)
        });
    let Some(receiver) = nullable_receiver else {
        return false;
    };
    let rendered = checker.diagnostic_type_name(receiver, &[receiver]);
    let report = crate::diagnostic_wording::unsafe_call(checker.file.language.reference, &rendered);
    checker.diags.report_error(checker.span(expression), report);
    true
}

fn enclosing_class_role(ty: Ty) -> ReceiverDeclarationRole {
    ReceiverDeclarationRole::EnclosingClass(
        ty.kotlin_class_internal()
            .expect("an enclosing receiver has a classifier identity"),
    )
}

/// Insert one recorded runtime receiver at its checked coordinate. A removed unavailable class
/// receiver can leave a reserved coordinate, so `receiver_depth` is not a `Vec` index. Keep the
/// vector in lookup order and shift only materialized runtime receivers; lexical singleton
/// sentinels are outside that coordinate space.
fn insert_runtime_receiver(receivers: &mut Vec<ImplicitReceiver>, mut receiver: ImplicitReceiver) {
    let receiver_depth = receiver.receiver_depth;
    assert_ne!(
        receiver_depth,
        usize::MAX,
        "a recorded runtime receiver has a checked coordinate"
    );
    // Find the insertion anchor before shifting coordinates. Existing vector order is the exact
    // lookup order, including scoped singleton receivers whose non-capture sentinel deliberately
    // is not a runtime coordinate. Anchoring on the next runtime rung keeps a nearer/middle
    // singleton on its original side of the reconstructed receiver.
    let position = receivers
        .iter()
        .position(|existing| {
            existing.receiver_depth != usize::MAX && existing.receiver_depth >= receiver_depth
        })
        .unwrap_or(receivers.len());
    for existing in receivers.iter_mut().filter(|existing| {
        existing.receiver_depth != usize::MAX && existing.receiver_depth >= receiver_depth
    }) {
        existing.receiver_depth += 1;
        existing.current = false;
    }
    receiver.current = position == 0;
    receivers.insert(position, receiver);
}

fn complete_class_receivers(
    receivers: &mut Vec<ImplicitReceiver>,
    class_receivers: impl IntoIterator<Item = (usize, Ty, usize)>,
) {
    for (label_index, ty, receiver_depth) in class_receivers {
        let role = enclosing_class_role(ty);
        if receivers
            .iter()
            .any(|receiver| receiver.class_receiver && receiver.receiver_role == Some(role))
        {
            continue;
        }
        insert_runtime_receiver(
            receivers,
            ImplicitReceiver {
                receiver_role: Some(role),
                ty,
                declared_ty: ty,
                identity: receiver_label_identity(label_index),
                extension_receiver: None,
                class_receiver: true,
                current: receiver_depth == 0,
                receiver_depth,
                dsl_shadowed: false,
                unavailable: false,
                proven_present: false,
            },
        );
    }
}

impl Checker<'_> {
    /// Resolve `this_labels[idx]` to the live semantic receiver rung in `scope`.
    pub(super) fn resolve_this_label_receiver(
        &self,
        scope: &CheckerScope<'_>,
        idx: usize,
    ) -> ImplicitReceiver {
        let ty = self.this_labels[idx].1;
        let top = self.this_labels.len() - 1;
        let label_depth = top - idx;
        let extension_declaration = self
            .extension_receiver_labels
            .iter()
            .rev()
            .find_map(|(index, span)| (*index == idx).then_some(*span));
        let semantic_receivers = self.implicit_receivers(scope);
        let receiver_role = self.this_labels[idx].3;
        // Named context parameters occupy receiver-tower rungs but do not enter the `this@label`
        // stack. Therefore label ordinal is not a receiver depth. Bind extension/receiver-lambda
        // labels through their exact declaration identity; only class labels, which have no source
        // receiver declaration, use the structural label depth completed by `implicit_receivers`.
        let receiver = match receiver_role {
            Some(role) => semantic_receivers
                .iter()
                .find(|receiver| receiver.receiver_role == Some(role)),
            None => semantic_receivers
                .iter()
                .find(|receiver| {
                    self.this_labels[idx].2 && receiver.identity == receiver_label_identity(idx)
                })
                .or_else(|| {
                    semantic_receivers.iter().find(|receiver| {
                        self.this_labels[idx].2
                            && receiver.class_receiver
                            && receiver.declared_ty.canonical_semantic() == ty.canonical_semantic()
                    })
                })
                .or_else(|| {
                    semantic_receivers
                        .iter()
                        .find(|receiver| receiver.receiver_depth == label_depth)
                }),
        }
        .copied();
        match (receiver, receiver_role) {
            (Some(receiver), _) => receiver,
            (None, Some(_)) => {
                panic!("a recorded labeled receiver remains in its declaration's tower")
            }
            (None, None) => ImplicitReceiver {
                receiver_role: None,
                ty,
                declared_ty: ty,
                identity: (0, label_depth),
                extension_receiver: extension_declaration,
                class_receiver: self.this_labels[idx].2,
                current: idx == top,
                receiver_depth: label_depth,
                dsl_shadowed: false,
                unavailable: false,
                proven_present: false,
            },
        }
    }

    /// The receiver tower with each receiver's declared type.
    pub(super) fn declared_implicit_receivers(
        &self,
        scope: &CheckerScope<'_>,
    ) -> Vec<ImplicitReceiver> {
        let mut receivers = declared_receivers(self, scope);
        for receiver in &mut receivers {
            let path = NarrowPath::root_only(super::scope::PathRoot::Receiver(receiver.identity));
            receiver.proven_present = self.lookup_path_narrowing(scope, &path).is_some();
        }
        receivers
    }

    pub(super) fn implicit_receiver_types(&self, scope: &CheckerScope<'_>) -> Vec<Ty> {
        self.implicit_receivers(scope)
            .into_iter()
            .map(|receiver| receiver.ty)
            .collect()
    }

    /// The source classifiers lexically enclosing `owner`, itself first. `owner` is not
    /// body-local, so every classifier asked about comes from the stable source and the chain is
    /// a fact of `owner` alone.
    pub(super) fn enclosing_source_classes(&self, owner: TypeName) -> std::sync::Arc<[TypeName]> {
        self.tower_facts
            .get_or_compute(super::tower_facts::TowerFact::Enclosing, owner, || {
                let source = self.fed_source();
                crate::symbol_resolver::lexical_enclosing_classifier_names(owner, |candidate| {
                    source.classifier(candidate).is_some()
                })
            })
    }

    /// The companions of `owner` and of everything it inherits, nearest first.
    fn companions_of(&self, owner: TypeName) -> std::sync::Arc<[TypeName]> {
        self.tower_facts
            .get_or_compute(super::tower_facts::TowerFact::Companions, owner, || {
                let source = self.fed_source();
                crate::symbol_resolver::applied_hierarchy(&source, Ty::obj_name(owner))
                    .into_iter()
                    .filter_map(|(inherited, _, _)| {
                        source.classifier(inherited).and_then(|class| {
                            class
                                .companion_object
                                .as_ref()
                                .map(|(_, companion)| *companion)
                        })
                    })
                    .collect()
            })
    }

    /// The receiver tower as a query sees it: each available rung's declared type, narrowed by
    /// the flow facts proved for it, with its captures. The class a constructor header is still
    /// initializing is not part of it; see `unavailable_implicit_receivers`.
    pub(super) fn implicit_receivers(&self, scope: &CheckerScope<'_>) -> Vec<ImplicitReceiver> {
        let mut receivers = self.implicit_receivers_with_unavailable(scope);
        if !binds_unavailable_member_first(self) {
            receivers.retain(|receiver| !receiver.unavailable);
        }
        receivers
    }

    /// The class rung a constructor header may not read yet, when the checker is inside one. It is
    /// the last candidate of a name or call: an applicable candidate from any other rung wins.
    pub(super) fn unavailable_implicit_receivers(
        &self,
        scope: &CheckerScope<'_>,
    ) -> Vec<ImplicitReceiver> {
        if binds_unavailable_member_first(self)
            || unavailable_dispatch_receiver(self, scope).is_none()
        {
            return Vec::new();
        }
        let mut receivers = self.implicit_receivers_with_unavailable(scope);
        receivers.retain(|receiver| receiver.unavailable);
        receivers
    }

    /// The receiver tower with each receiver's declared type, narrowed by the flow facts proved
    /// for it, with its captures. The declared tower is built once and handed to the narrowing
    /// step.
    fn implicit_receivers_with_unavailable(
        &self,
        scope: &CheckerScope<'_>,
    ) -> Vec<ImplicitReceiver> {
        #[cfg(test)]
        let builds_before = TOWER_BUILDS.with(std::cell::Cell::get);
        let mut receivers = self.declared_implicit_receivers(scope);
        self.narrow_current_implicit_receiver(scope, &mut receivers);
        self.capture_implicit_receivers(&mut receivers);
        #[cfg(test)]
        {
            let built = TOWER_BUILDS.with(std::cell::Cell::get) - builds_before;
            MAX_BUILDS_PER_QUERY.with(|max| max.set(max.get().max(built)));
        }
        receivers
    }
}

// Counts tower constructions so a test can prove one receiver query builds the tower once.
#[cfg(test)]
thread_local! {
    pub(super) static TOWER_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static MAX_BUILDS_PER_QUERY: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn declared_receivers(
    checker: &Checker<'_>,
    scope: &CheckerScope<'_>,
) -> Vec<ImplicitReceiver> {
    #[cfg(test)]
    TOWER_BUILDS.with(|builds| builds.set(builds.get() + 1));
    // Scope owns receiver ordering. Do not reconstruct it from labels or deduplicate equal types:
    // two same-typed receivers remain distinct runtime values and the selected depth is the exact
    // identity handed to lowering.
    let mut receivers = scope
        .implicit_receivers_with_declarations()
        .into_iter()
        .enumerate()
        .map(
            |(coordinate, (ty, extension_receiver, identity, class_receiver))| {
                let singleton_receiver = scope.implicit_receiver_is_singleton(identity);
                ImplicitReceiver {
                    receiver_role: if class_receiver {
                        Some(enclosing_class_role(ty))
                    } else {
                        scope.implicit_receiver_role(identity)
                    },
                    ty,
                    declared_ty: ty,
                    identity,
                    extension_receiver,
                    class_receiver,
                    current: coordinate == 0,
                    receiver_depth: if singleton_receiver {
                        usize::MAX
                    } else {
                        coordinate
                    },
                    dsl_shadowed: false,
                    unavailable: false,
                    proven_present: false,
                }
            },
        )
        .collect::<Vec<_>>();
    let unavailable_class_receiver = unavailable_dispatch_receiver(checker, scope);
    // A superclass-constructor argument is evaluated before the current class instance exists.
    // Remove that exact class-rung identity, not the first same-typed receiver: a receiver lambda
    // may introduce another `Outer.Inner` immediately above it, and that value remains valid.
    if let Some(unavailable) = unavailable_class_receiver {
        for receiver in &mut receivers {
            receiver.unavailable |= receiver.identity == unavailable;
        }
    }
    // A retained local/anonymous classifier can be checked independently from the expression
    // that introduced it. Its captured receiver labels carry the already-selected semantic
    // types and exact declaration roles. Reinstall a missing rung,
    // or repair a provisional `Pending` receiver on a live postponed-inference scope, without
    // changing an existing runtime identity.
    if let Some(top) = checker.this_labels.len().checked_sub(1) {
        for (index, (_, ty, is_class, role)) in checker.this_labels.iter().enumerate().rev() {
            if *is_class || ty.mentions_pending() {
                continue;
            }
            let Some(role) = role else {
                continue;
            };
            if let Some(receiver) = receivers
                .iter_mut()
                .find(|receiver| receiver.receiver_role == Some(*role))
            {
                if receiver.ty.mentions_pending() {
                    receiver.ty = *ty;
                }
            } else {
                let depth = top - index;
                // A live class/dispatch rung can already occupy this coordinate. The retained
                // declaration role is nearer in the original tower, so insert it and shift only
                // runtime-coordinate receivers. Singleton entries use the sentinel depth and are
                // materialized independently.
                insert_runtime_receiver(
                    &mut receivers,
                    ImplicitReceiver {
                        receiver_role: Some(*role),
                        ty: *ty,
                        declared_ty: *ty,
                        identity: (0, depth),
                        extension_receiver: None,
                        class_receiver: false,
                        current: depth == 0,
                        receiver_depth: depth,
                        dsl_shadowed: false,
                        unavailable: false,
                        proven_present: false,
                    },
                );
            }
        }
    }
    // Nested declarations are stored flat in the AST, so an inner class's `ScopeKind::Class`
    // rung carries its current receiver while `this_labels` carries the semantic `inner_of`
    // chain. Complete that same receiver tower here. These are runtime receivers (unlike the
    // lexical-classifier fall-through below), and their ordinal is the exact `this$0` walk that
    // lowering consumes. Do not deduplicate equal types: recursively nested instances of the
    // same classifier are distinct values.
    let class_receivers = checker
        .this_labels
        .iter()
        .enumerate()
        .rev()
        .filter(|(index, (label, ty, is_class, _))| {
            *is_class
                || (*index + 1 < checker.this_labels.len()
                    && ty
                        .obj_internal()
                        .is_some_and(|owner| checker.classifier_has_enum_entry(owner, label)))
        })
        .skip(usize::from(unavailable_class_receiver.is_some()))
        .map(|(label_index, (_, ty, _, _))| {
            let receiver_depth = checker
                .this_labels
                .len()
                .checked_sub(label_index + 1)
                .expect("an enclosing class label has a receiver coordinate");
            (label_index, *ty, receiver_depth)
        })
        .collect::<Vec<_>>();
    complete_class_receivers(&mut receivers, class_receivers);
    // A declaration nested in an `object` does not capture an outer instance, but the lexical
    // singleton is still an implicit receiver in Kotlin. Add only resolved object classifiers
    // from the lexical owner chain; ordinary nested classes remain a receiver cut. Lowering can
    // materialize this exact selection from the object's `INSTANCE`, so no storage inference or
    // name-based retry is involved.
    let unavailable_owner = unavailable_class_receiver
        .and_then(|identity| unavailable_rung_ty(scope, identity))
        .and_then(|ty| ty.kotlin_class_internal());
    for owner in checker.lexical_source_class_names() {
        if unavailable_owner == Some(owner) {
            continue;
        }
        let receiver = Ty::obj_name(owner);
        if checker.classifier_is_object(owner)
            && !receivers
                .iter()
                .any(|existing: &ImplicitReceiver| existing.ty == receiver)
        {
            receivers.push(ImplicitReceiver {
                receiver_role: None,
                ty: receiver,
                declared_ty: receiver,
                identity: (0, receivers.len()),
                extension_receiver: None,
                class_receiver: false,
                current: false,
                receiver_depth: usize::MAX,
                dsl_shadowed: false,
                unavailable: false,
                proven_present: false,
            });
        }
    }
    // Companions of the lexically enclosing classes AND of everything they inherit: a subclass
    // reaches its superclass's companion members by bare name (`open class A { companion object
    // { fun getO() } }; class C : A() { fun t() = getO() }`). Nearest first — the own companion
    // outranks an inherited one — and every rung is kept, not just the first class that has one,
    // because two levels of the chain may each declare different members.
    let companions = checker
        .lexical_source_class_names()
        .into_iter()
        .flat_map(|owner| checker.companions_of(owner).to_vec())
        .collect::<Vec<_>>();
    for companion in companions {
        if checker.annotated_classifier == Some(companion) || unavailable_owner == Some(companion) {
            continue;
        }
        let ty = Ty::obj_name(companion);
        if !receivers.iter().any(|receiver| receiver.ty == ty) {
            receivers.push(ImplicitReceiver {
                receiver_role: None,
                ty,
                declared_ty: ty,
                identity: (0, receivers.len()),
                extension_receiver: None,
                class_receiver: false,
                current: false,
                receiver_depth: usize::MAX,
                dsl_shadowed: false,
                unavailable: false,
                proven_present: false,
            });
        }
    }
    checker.mark_dsl_shadowed_receivers(scope, &mut receivers);
    receivers
}

impl ImplicitReceiver {
    /// The single-entry receiver tower a DECLARATION has during signature evaluation. There is no
    /// lexical scope to take an identity from: the declaration's own dispatch receiver is the whole
    /// tower, so it is the current receiver at depth 0.
    pub(super) fn signature_receiver(ty: Ty) -> Self {
        ImplicitReceiver {
            receiver_role: None,
            ty,
            declared_ty: ty,
            identity: (0, 0),
            extension_receiver: None,
            class_receiver: true,
            current: true,
            receiver_depth: 0,
            dsl_shadowed: false,
            unavailable: false,
            proven_present: false,
        }
    }
}

/// Runtime identity of the implicit receiver selected by semantic resolution.
///
/// `ty` is the receiver type used to select the member. `current` is deliberately separate: a
/// generated subclass can implement the current receiver at runtime (an enum-entry body is checked
/// as `A` but lowered with `this: A$Entry`). Lowering must load that receiver by identity instead of
/// repeating a subtype search from the physical scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImplicitReceiverSelection {
    pub ty: Ty,
    pub current: bool,
    /// Position in the checker receiver tower, nearest first. Lowering consumes this stable scope
    /// coordinate instead of searching same-typed receivers again.
    pub receiver_depth: usize,
    /// Exact stable classifier declaration for a class-receiver rung. This makes labeled and
    /// captured enclosing `this` values independent of unrelated receiver-tower rungs.
    pub classifier: Option<crate::fir::DeclarationId>,
    /// Exact lexical binding for a context receiver parameter. Ordinary dispatch/extension receivers
    /// leave this unset and use their receiver coordinate.
    pub context_binding: Option<ContextBinding>,
    /// Exact singleton declaration when the selected receiver is a lexical object rather than a
    /// scoped `this` value. `None` means lowering must materialize the selected scoped receiver.
    pub singleton: Option<SingletonValue>,
    /// The named `object` or `companion object` a class-receiver rung is, whether or not this
    /// selection materializes it directly. A callable nested in the object's own member (a lambda
    /// or local function) has no receiver slot of its own, so checked FIR reads the object's
    /// value from this fact rather than capturing the receiver.
    pub object_receiver: Option<SingletonValue>,
    /// The selected rung is a context parameter rather than a dispatch, extension or lambda
    /// receiver. kotlinc reads a context parameter passed as an implicit context argument with no
    /// source offsets, while it reads a receiver at the call's own.
    pub context_parameter: bool,
    /// Declaration identity for a context receiver without a lexical alias.
    pub(crate) context_receiver_role: Option<ReceiverDeclarationRole>,
    /// Role-authenticated frame changes, consumed only for construction-site forwards.
    pub(crate) construction_sites: Vec<constructor_receiver_frames::ConstructorReceiverProjection>,
    /// The classifier a smart cast narrowed the receiver to, where the access that selected it has
    /// no expression of its own to key the cast (a write through a bare name). The receiver is
    /// loaded as `ty` and cast to this.
    pub narrowed_to: Option<TypeName>,
}

impl ImplicitReceiverSelection {
    /// Matching selection for a signature-evaluation receiver tower.
    pub(super) fn signature_receiver(ty: Ty) -> Self {
        ImplicitReceiverSelection {
            ty,
            current: true,
            receiver_depth: 0,
            classifier: None,
            context_binding: None,
            singleton: None,
            object_receiver: None,
            context_parameter: false,
            context_receiver_role: None,
            narrowed_to: None,
            construction_sites: Vec::new(),
        }
    }
}

impl<'a> Checker<'a> {
    /// The label of the receiver `lambda` binds, given the implicit label of the call it is passed
    /// to. An explicit label on the literal replaces that label for every semantic target the
    /// lambda owns, its extension receiver (`this@label`) as well as its local returns. An
    /// anonymous function takes no label from the call.
    pub(super) fn lambda_receiver_label<'label>(
        &self,
        lambda: ExprId,
        call_label: Option<&'label str>,
    ) -> Option<&'label str>
    where
        'a: 'label,
    {
        let file = self.file;
        let call_label = call_label.filter(|_| !file.anon_fun_lambdas.contains(&lambda.0));
        file.lambda_labels
            .get(&lambda.0)
            .map(String::as_str)
            .or(call_label)
    }

    /// Record that `expression` reads, or binds, the receiver of a labelled lambda.
    pub(super) fn note_labelled_lambda_receiver(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        receiver: ImplicitReceiver,
    ) {
        if scope
            .implicit_receiver_lambda_label(receiver.identity)
            .is_some()
        {
            self.labelled_lambda_receiver_reads.insert(expression);
        } else {
            self.labelled_lambda_receiver_reads.remove(&expression);
        }
    }
}

impl Checker<'_> {
    /// Report an expression whose selection landed on the class rung a constructor header may not
    /// read yet, at the name it binds.
    pub(super) fn check_expression_unavailable_instance(&mut self, expression: ExprId) {
        let (used, span) = match self.file.expr(expression) {
            Expr::Call { callee, .. } => (
                self.unavailable_instance_uses.remove(&expression)
                    | self.unavailable_instance_uses.remove(callee),
                self.span(*callee),
            ),
            _ => (
                self.unavailable_instance_uses.remove(&expression),
                self.span(expression),
            ),
        };
        if self.discover_anonymous_captures || !used {
            return;
        }
        self.diags.report_error(
            span,
            crate::diagnostic_wording::instance_access_before_super_call(),
        );
    }

    /// Preserve the receiver selected for a bare member access, including a receiver-lambda capture.
    /// Lowering must not repeat this lookup.
    pub(super) fn mark_implicit_receiver_selection(
        &mut self,
        expression: ExprId,
        receiver: ImplicitReceiver,
    ) {
        let mut selection = self.implicit_receiver_selection(receiver);
        if receiver.ty != receiver.declared_ty {
            if let Some(owner) = receiver.ty.non_null().obj_internal() {
                self.narrowed_this_member.insert(expression, owner);
                selection.ty = receiver.declared_ty;
            }
        }
        self.record_implicit_receiver_selection(expression, receiver, selection);
    }

    /// Preserve the chosen coordinate and type of a receiver used as a value or by a member.
    pub(super) fn record_implicit_receiver_selection(
        &mut self,
        expression: ExprId,
        receiver: ImplicitReceiver,
        selection: ImplicitReceiverSelection,
    ) {
        if self.is_script_receiver(receiver.declared_ty) {
            self.script_receiver_members.insert(expression);
        }
        let record_use = selection.singleton.is_none();
        self.implicit_receiver_selections
            .insert(expression, selection);
        self.implicit_receiver_identities
            .insert(expression, receiver.identity);
        self.record_dsl_scope_use(expression, receiver);
        if receiver.unavailable {
            self.unavailable_instance_uses.insert(expression);
        }
        self.record_lambda_receiver_use(expression, &receiver);
        if record_use {
            self.mark_extension_receiver_used(expression, receiver);
        }
    }

    /// The declaration of a class receiver's own classifier. A class receiver's declared type is
    /// its class; the narrowed view of the value never names a different one.
    pub(super) fn class_receiver_classifier(
        &self,
        receiver: &ImplicitReceiver,
    ) -> Option<crate::fir::DeclarationId> {
        if !receiver.class_receiver {
            return None;
        }
        self.resolved_index?
            .classifier_declaration(receiver.declared_ty.non_null().kotlin_class_internal()?)
    }

    /// [`Self::implicit_receiver_selection`] for a write through a bare name: a narrowed receiver
    /// is selected at its declared type with the cast recorded on the selection itself.
    pub(super) fn implicit_write_receiver_selection(
        &self,
        receiver: ImplicitReceiver,
    ) -> ImplicitReceiverSelection {
        let mut selection = self.implicit_receiver_selection(receiver);
        if receiver.ty != receiver.declared_ty {
            if let Some(owner) = receiver.ty.non_null().obj_internal() {
                selection.ty = receiver.declared_ty;
                selection.narrowed_to = Some(owner);
            }
        }
        selection
    }

    pub(super) fn implicit_receiver_selection(
        &self,
        receiver: ImplicitReceiver,
    ) -> ImplicitReceiverSelection {
        // A flow intersection is a semantic view of the receiver value, not a type it can be
        // loaded as: the value keeps its declared type, and a member owned by one constituent
        // reaches it through the smart cast recorded in `narrowed_this_member`.
        let ty = if matches!(receiver.ty.non_null().kind(), TyKind::Intersection(_)) {
            receiver.declared_ty
        } else {
            receiver.ty
        };
        ImplicitReceiverSelection {
            ty,
            current: receiver.current,
            receiver_depth: receiver.receiver_depth,
            classifier: self.class_receiver_classifier(&receiver),
            context_binding: None,
            singleton: self.selected_implicit_singleton(&receiver, receiver.ty, receiver.current),
            object_receiver: self.named_object_receiver(&receiver),
            context_parameter: receiver
                .receiver_role
                .is_some_and(ReceiverDeclarationRole::is_context_parameter),
            context_receiver_role: receiver
                .receiver_role
                .filter(|role| role.is_context_parameter()),
            narrowed_to: None,
            construction_sites: self
                .constructor_receiver_frames
                .iter()
                .filter_map(|frame| frame.selected(receiver))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::Span;

    fn runtime_receiver(
        ty: Ty,
        role: Option<ReceiverDeclarationRole>,
        class_receiver: bool,
        receiver_depth: usize,
    ) -> ImplicitReceiver {
        ImplicitReceiver {
            receiver_role: role,
            ty,
            declared_ty: ty,
            identity: (1, receiver_depth),
            extension_receiver: None,
            class_receiver,
            current: receiver_depth == 0,
            receiver_depth,
            dsl_shadowed: false,
            unavailable: false,
            proven_present: false,
        }
    }

    fn lambda_role() -> ReceiverDeclarationRole {
        ReceiverDeclarationRole::Lambda {
            expression: Span { lo: 7, hi: 19 },
            slot: LambdaReceiverSlot::Extension,
        }
    }

    #[test]
    fn recorded_receiver_uses_checked_order_after_an_unavailable_class_gap() {
        let outer = Ty::obj("CaptureOuter");
        let mut receivers = vec![runtime_receiver(
            outer,
            Some(enclosing_class_role(outer)),
            true,
            1,
        )];
        let lambda = Ty::obj("CaptureToken");
        insert_runtime_receiver(
            &mut receivers,
            runtime_receiver(lambda, Some(lambda_role()), false, 1),
        );

        assert_eq!(receivers.len(), 2);
        assert_eq!(receivers[0].receiver_role, Some(lambda_role()));
        assert_eq!(receivers[0].receiver_depth, 1);
        assert_eq!(
            receivers[1].receiver_role,
            Some(enclosing_class_role(outer))
        );
        assert_eq!(receivers[1].receiver_depth, 2);
    }

    #[test]
    fn class_completion_matches_exact_roles_across_a_recorded_receiver() {
        let current = Ty::obj("CaptureCurrent");
        let outer = Ty::obj("CaptureOuter");
        let token = Ty::obj("CaptureToken");
        let mut receivers = vec![
            runtime_receiver(current, Some(enclosing_class_role(current)), true, 0),
            runtime_receiver(token, Some(lambda_role()), false, 1),
            runtime_receiver(outer, Some(enclosing_class_role(outer)), true, 2),
        ];

        complete_class_receivers(&mut receivers, [(2, current, 0), (0, outer, 2)]);

        assert_eq!(receivers.len(), 3);
        assert_eq!(
            receivers[0].receiver_role,
            Some(enclosing_class_role(current))
        );
        assert_eq!(receivers[1].receiver_role, Some(lambda_role()));
        assert_eq!(
            receivers[2].receiver_role,
            Some(enclosing_class_role(outer))
        );
        assert_eq!(
            receivers
                .iter()
                .filter(|receiver| receiver.receiver_role == Some(enclosing_class_role(outer)))
                .count(),
            1
        );
    }

    #[test]
    fn runtime_insertion_keeps_a_nearest_scoped_singleton_first() {
        let singleton = Ty::obj("CaptureSingleton");
        let outer = Ty::obj("CaptureOuter");
        let mut singleton_receiver = runtime_receiver(singleton, None, false, usize::MAX);
        singleton_receiver.current = true;
        let mut receivers = vec![
            singleton_receiver,
            runtime_receiver(outer, Some(enclosing_class_role(outer)), true, 1),
        ];
        let token = Ty::obj("CaptureToken");
        insert_runtime_receiver(
            &mut receivers,
            runtime_receiver(token, Some(lambda_role()), false, 1),
        );

        assert_eq!(receivers.len(), 3);
        assert_eq!(receivers[0].ty, singleton);
        assert!(receivers[0].current);
        assert_eq!(receivers[0].receiver_depth, usize::MAX);
        assert_eq!(receivers[1].receiver_role, Some(lambda_role()));
        assert_eq!(receivers[1].receiver_depth, 1);
        assert_eq!(receivers[2].receiver_depth, 2);
    }

    #[test]
    fn runtime_insertion_preserves_a_middle_scoped_singleton_rung() {
        let current = Ty::obj("CaptureCurrent");
        let singleton = Ty::obj("CaptureSingleton");
        let outer = Ty::obj("CaptureOuter");
        let mut receivers = vec![
            runtime_receiver(current, Some(enclosing_class_role(current)), true, 0),
            runtime_receiver(singleton, None, false, usize::MAX),
            runtime_receiver(outer, Some(enclosing_class_role(outer)), true, 2),
        ];
        let token = Ty::obj("CaptureToken");
        insert_runtime_receiver(
            &mut receivers,
            runtime_receiver(token, Some(lambda_role()), false, 1),
        );

        assert_eq!(
            receivers
                .iter()
                .map(|receiver| receiver.receiver_depth)
                .collect::<Vec<_>>(),
            vec![0, usize::MAX, 1, 3]
        );
        assert_eq!(receivers[1].ty, singleton);
        assert_eq!(receivers[2].receiver_role, Some(lambda_role()));
    }

    fn check_frontend_diagnostics(source: &str) -> (usize, Vec<String>) {
        use crate::features::Session;
        use crate::source::SourceInput;
        MAX_BUILDS_PER_QUERY.with(|max| max.set(0));
        let inputs = [SourceInput::kotlin(source).with_file_stem("ReceiverTowerBuilds")];
        let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(
            crate::toolchain::jvm_classpath_jars_for(source),
        ));
        let mut diagnostics = crate::diag::DiagSink::new();
        let analysis = crate::frontend::analyze_source_set_in(
            &inputs,
            crate::frontend::PlatformProvider::jvm(Box::new(
                crate::jvm::jvm_libraries::JvmLibraries::new(classpath)
                    .expect("JVM provider initialization"),
            )),
            &Session::default(),
            &mut diagnostics,
        );
        let _ = crate::frontend::check_frontend_only(analysis, &mut diagnostics);
        (
            MAX_BUILDS_PER_QUERY.with(std::cell::Cell::get),
            diagnostics.diags.into_iter().map(|diag| diag.msg).collect(),
        )
    }

    #[test]
    fn one_implicit_receiver_query_builds_the_declared_tower_once() {
        let source = r#"class Box(val size: Int) {
    fun double(): Int = size + size
}
"#;
        let (builds, diags) = check_frontend_diagnostics(source);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(builds, 1);
    }

    #[test]
    fn unavailable_object_or_companion_is_excluded_from_its_super_constructor_receivers() {
        for source in [
            "abstract class Base(val x: String)\nobject O : Base(ok) { val ok = \"OK\" }\n",
            "abstract class Base(val x: String)\nclass Host { companion object : Base(ok) { val ok = \"OK\" } }\n",
            "abstract class Base(val x: String)\ninterface IHost { companion object : Base(ok) { val ok = \"OK\" } }\n",
        ] {
            let (_, diags) = check_frontend_diagnostics(source);
            assert_eq!(
                diags,
                vec!["Cannot access '<this>' before the instance has been initialized."]
            );
        }

        let nested_outer_available = r#"// WITH_STDLIB
abstract class Base(val x: String)
object Outer {
    fun outerOk() = "OK"
    object Inner : Base(run { outerOk() })
}
"#;
        let (_, diags) = check_frontend_diagnostics(nested_outer_available);
        assert!(diags.is_empty(), "{diags:?}");
    }
}

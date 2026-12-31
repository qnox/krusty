//! What a local class or anonymous object captures at its construction site: the checker's
//! contract with checked FIR, which turns each capture into a constructor parameter and field.

use super::capture_storage::{
    anonymous_body_expressions, anonymous_descendant_uses_name, anonymous_descendant_writes_name,
    anonymous_descendants, enclosing_value_visible_beside_member, ConstructorArgumentUses,
};
use super::receiver_uses::{ReceiverUseSite, ReceiverUseSites};
use super::scope::{ContextReceiverKind, NarrowPath, Ns, PathRoot};
use super::{
    capture_field_order, AnonymousLexicalClassScope, Checker, CheckerScope, ExprLowering,
    ReceiverFnValueOrigin, ResolvedCall, StmtLowering,
};
use crate::ast::{ClassDecl, DeclId, ExprId, File, StmtId};
use crate::diag::Span;
use crate::fir::{CapturedCallableOwner, FirCapturedReceiver};
use crate::fx_hash::HashMap;
use crate::types::{CapturedContextKind, Ty};

#[cfg(test)]
mod tests;

/// Project completed Pass-1 selections into the current retained file before checking its bodies.
/// A selected empty vector is authoritative; an absent record remains absent. Finalized checking
/// uses stable classifier identity to reach the original Pass-1 arena, never a coincident parser ID.
pub(super) fn published_captures(
    file: &File,
    file_index: u32,
    pass_one: &super::SymbolTable,
    active: Option<&crate::fir::ActiveSourceDeclarations>,
    index: Option<&crate::fir::ResolvedModuleIndex>,
) -> HashMap<DeclId, Vec<AnonymousObjectCapture>> {
    file.anonymous_object_classes
        .values()
        .copied()
        .filter_map(|declaration| {
            let (original, first_owner) = match active {
                Some(active) => {
                    let stable = active.canonical_classifier_declaration(
                        declaration,
                        index.expect("active declarations require their finalized index"),
                    )?;
                    let class = pass_one.class_by_stable_declaration(stable)?;
                    if class.source_file != file_index {
                        return None;
                    }
                    (class.source_decl?, class.internal)
                }
                // Annotation-only legacy fragments still hold the same Pass-1 parser arena.
                None => {
                    let class = pass_one.classes.values().find(|class| {
                        class.source_file == file_index && class.source_decl == Some(declaration)
                    })?;
                    (declaration, class.internal)
                }
            };
            pass_one
                .anonymous_object_captures
                .get(&(file_index, original))
                .cloned()
                .map(|mut captures| {
                    for capture in &mut captures {
                        if matches!(capture.source, AnonymousObjectCaptureSource::LexicalValue)
                            && capture.lexical_binding.is_some()
                        {
                            capture.capture_dependency = capture.logical_identity(first_owner);
                        }
                    }
                    (declaration, captures)
                })
        })
        .collect()
}

/// What a visit knows about a captured value's type, least first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum CaptureTypeKnowledge {
    /// It waits on inference that has not run yet.
    Pending,
    /// It holds an inference variable of a call that is still being solved; that call's solution
    /// completes it.
    AwaitingCall,
    Determined,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnonymousObjectCapture {
    /// Declared entry member, distinct from an ordinary lexical capture field.
    pub(super) enum_entry_storage: Option<super::enum_entry_properties::EnumEntryStorage>,
    pub name: String,
    pub ty: Ty,
    /// The enclosing mutable local is represented by one shared cell rather than copied by value.
    /// This is a semantic capture decision; the backend chooses the cell representation.
    pub shared_cell: bool,
    /// Physical value captured by the generated class. A delegated property's semantic type remains
    /// `ty`, while its immutable delegate object is the constructor/field payload.
    pub storage_ty: Option<Ty>,
    /// Semantic source of the captured value. Keep this separate from `name`: `this$0` is one JVM
    /// field spelling, not a reliable front-end discriminator. A backend or future target may choose
    /// a different physical name while the enclosing-instance meaning remains unchanged.
    pub source: AnonymousObjectCaptureSource,
    /// Source-level receiver label required while a retained inline/local classifier body is
    /// checked in isolation. This is present only for an implicit receiver capture; checked FIR
    /// consumes the semantic receiver coordinate and does not retain the spelling.
    pub receiver_label: Option<Box<str>>,
    /// What a captured receiver was in source, which names the capture's field; `None` for a
    /// captured value.
    pub receiver: Option<FirCapturedReceiver>,
    /// Receiver-tower coordinate this capture represented before any enclosing anonymous field
    /// became its physical source. A forwarded super argument is evaluated outside that enclosing
    /// constructor and therefore rematerializes this semantic receiver rather than reading the
    /// field. Keep the complete typed coordinate: depth alone cannot distinguish a class receiver
    /// from an extension/context receiver, and `current` is independent of its numeric depth.
    pub semantic_receiver: Option<AnonymousObjectReceiverSource>,
    /// Number of distinct same-named lexical bindings nearer than the selected source at this
    /// construction site. This is a bounded-checker coordinate, not a source location; checked FIR
    /// consumes it while the active lexical scopes still exist.
    pub(crate) lexical_shadow_depth: u32,
    /// Lexical identity of the captured value's binding: two same-named values (a shadowing local
    /// and the context value it hides) are two captures with distinct identities. Absent for a
    /// receiver, and for a value that is not a function-local binding.
    pub(crate) lexical_binding: Option<u32>,
    pub(crate) lexical_declaration: Option<super::lexical_bindings::LexicalValueDeclaration>,
    /// Required constructor-transport family retained by a transitive capture. Its selected
    /// operand can belong to another family; direct captures establish their own identity.
    pub(crate) capture_dependency: Option<crate::fir::ClassCaptureIdentity>,
    /// Constructor requirements proven to read this same resolved lexical value. They are lookup
    /// views of this one capture, not additional fields or changes to its canonical family.
    pub(crate) constructor_projections: Vec<crate::fir::ClassCaptureIdentity>,
    /// Stable identity of the implicit-receiver rung this capture holds. Absent for lexical values
    /// and for an enclosing class instance. Two classifiers that capture the same rung share it;
    /// the callable or lambda label is not this identity.
    pub(crate) receiver_capture: Option<u32>,
    /// Stable declaration/classifier role used to find the same semantic receiver after a scope
    /// rebuild. Enclosing instances carry a role but deliberately have no closure id above.
    pub(crate) receiver_role: Option<super::ReceiverDeclarationRole>,
}

impl AnonymousObjectCapture {
    /// Direct receiver operands correlate by their declaration role across reconstructed towers.
    /// Their current/depth coordinates belong only to this visit's construction site.
    pub(super) fn same_direct_receiver(&self, other: &Self) -> bool {
        matches!(
            (self.source, other.source),
            (
                AnonymousObjectCaptureSource::ImplicitReceiver { .. },
                AnonymousObjectCaptureSource::ImplicitReceiver { .. }
            ) | (
                AnonymousObjectCaptureSource::EnclosingInstance { .. },
                AnonymousObjectCaptureSource::EnclosingInstance { .. }
            )
        ) && self.receiver_role.is_some()
            && self.receiver_role == other.receiver_role
            && self.receiver_capture == other.receiver_capture
    }

    /// The captured transport family is anchored once; its selected source may be a different
    /// class's storage when the resolver proved a lexical forward mapping.
    pub(crate) fn logical_identity(
        &self,
        first_owner: crate::types::TypeName,
    ) -> Option<crate::fir::ClassCaptureIdentity> {
        self.capture_dependency
            .or_else(|| self.source_identity(first_owner))
    }

    /// The logical identity of the exact operand from which this capture is initialized.
    pub(crate) fn source_identity(
        &self,
        first_owner: crate::types::TypeName,
    ) -> Option<crate::fir::ClassCaptureIdentity> {
        use crate::fir::ClassCaptureIdentity;
        match self.source {
            AnonymousObjectCaptureSource::ClassStorage(storage) => Some(storage.identity),
            AnonymousObjectCaptureSource::EnumEntryPropertyStorage { owner, field } => {
                Some(ClassCaptureIdentity::DeclaredProperty {
                    owner,
                    ordinal: field,
                })
            }
            _ => self
                .receiver_capture
                .map(ClassCaptureIdentity::Receiver)
                .or_else(|| match self.receiver_role {
                    Some(super::ReceiverDeclarationRole::EnclosingClass(owner)) => {
                        Some(ClassCaptureIdentity::EnclosingClass(owner))
                    }
                    _ => self
                        .lexical_binding
                        .map(|binding| ClassCaptureIdentity::Value {
                            owner: first_owner,
                            binding,
                        }),
                }),
        }
    }

    /// Both identities are proven views of this one realized capture, not additional storage.
    pub(crate) fn represents_identity(
        &self,
        owner: crate::types::TypeName,
        identity: crate::fir::ClassCaptureIdentity,
    ) -> bool {
        self.logical_identity(owner) == Some(identity)
            || self.source_identity(owner) == Some(identity)
    }

    pub(super) fn retain_constructor_projections(
        &mut self,
        projections: &[crate::fir::ClassCaptureIdentity],
    ) {
        for &projection in projections {
            if !self.constructor_projections.contains(&projection) {
                self.constructor_projections.push(projection);
            }
        }
    }

    /// Preserve the required transport identity before projecting its resolved source operand.
    pub(super) fn forwarded_from(
        mut self,
        first_owner: crate::types::TypeName,
        source: AnonymousObjectCaptureSource,
    ) -> Option<Self> {
        let wanted = self.logical_identity(first_owner)?;
        self.source = source;
        self.capture_dependency = Some(wanted);
        Some(self)
    }

    pub fn stored_ty(&self) -> Ty {
        self.storage_ty.unwrap_or(self.ty)
    }

    /// Whether the captured value's type is not known yet: it still waits on pending inference, or
    /// it holds an inference variable of a call that is still being solved (a builder lambda's
    /// receiver before the builder call completes). Such a capture is provisional; the visit after
    /// the owning call is solved records its determined type.
    pub(super) fn has_undetermined_type(&self) -> bool {
        self.type_knowledge() != CaptureTypeKnowledge::Determined
    }

    /// How much is known about the captured value's type, for preferring the better-informed of
    /// two visits.
    pub(super) fn type_knowledge(&self) -> CaptureTypeKnowledge {
        let types = || [Some(self.ty), self.storage_ty].into_iter().flatten();
        if types().any(Ty::mentions_pending) {
            CaptureTypeKnowledge::Pending
        } else if types().any(Ty::mentions_type_variable) {
            CaptureTypeKnowledge::AwaitingCall
        } else {
            CaptureTypeKnowledge::Determined
        }
    }
}

/// A selected captured value and the classifier scope that made it visible. Logical identity
/// survives forwarding and layout reconciliation; no provisional field position crosses into FIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassStorageSource {
    pub(crate) owner: crate::types::TypeName,
    pub(crate) identity: crate::fir::ClassCaptureIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnonymousObjectCaptureSource {
    LexicalValue,
    /// A field of the exact classifier selected at the construction site.
    ClassStorage(ClassStorageSource),
    /// A declared entry property keeps its own declaration-local field coordinate. It is never
    /// an ordinal in an anonymous constructor's generated capture prefix.
    EnumEntryPropertyStorage {
        owner: crate::types::TypeName,
        field: u32,
    },
    /// Exact class-receiver rung selected at the construction site.
    EnclosingInstance {
        current: bool,
        depth: u32,
    },
    /// A receiver introduced by an enclosing extension/receiver-function/context rung. The
    /// coordinate is relative to the construction body's checked receiver tower. The recorded
    /// declaration role owns its identity across visits; the field spelling proves neither.
    ImplicitReceiver {
        current: bool,
        depth: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnonymousObjectReceiverSource {
    EnclosingInstance { current: bool, depth: u32 },
    ImplicitReceiver { current: bool, depth: u32 },
}

impl AnonymousObjectReceiverSource {
    pub(crate) const fn depth(self) -> u32 {
        match self {
            Self::EnclosingInstance { depth, .. } | Self::ImplicitReceiver { depth, .. } => depth,
        }
    }
}

impl Checker<'_> {
    /// What the implicit receiver `identity` was in source: the instance of the enclosing class
    /// when `class_receiver` carries that instance's type, a context parameter of its kind, the
    /// extension receiver of the named callable declared at `extension`, or a receiver lambda's.
    pub(super) fn captured_receiver(
        &self,
        scope: &CheckerScope<'_>,
        identity: (usize, usize),
        extension: Option<Span>,
        class_receiver: Option<Ty>,
    ) -> Option<FirCapturedReceiver> {
        if let Some(ty) = class_receiver {
            return Some(enclosing_instance(ty));
        }
        if let Some(context) = scope.implicit_receiver_context(identity) {
            let kind = match context.kind {
                ContextReceiverKind::Anonymous => CapturedContextKind::Anonymous,
                ContextReceiverKind::FunctionType => CapturedContextKind::FunctionType,
                ContextReceiverKind::LegacyReceiver => CapturedContextKind::LegacyReceiver,
                ContextReceiverKind::Named => unreachable!("a named context value is no receiver"),
            };
            return published_context_receiver(kind, context.types, context.index);
        }
        let Some(declaration) = extension else {
            let label = scope
                .implicit_receiver_lambda_label(identity)
                .map(String::into_boxed_str);
            return Some(if scope.implicit_receiver_lambda_suspend(identity) {
                FirCapturedReceiver::SuspendLambda(label)
            } else {
                FirCapturedReceiver::Lambda(label)
            });
        };
        let (index, _) = self
            .extension_receiver_labels
            .iter()
            .rev()
            .find(|(_, candidate)| *candidate == declaration)
            .expect("an extension callable's receiver is labeled while its body is checked");
        let (label, _, _, _) = &self.this_labels[*index];
        let owner = if self.local_function_receivers.contains(&declaration) {
            CapturedCallableOwner::LocalFunction
        } else {
            CapturedCallableOwner::Declaration
        };
        Some(FirCapturedReceiver::Callable {
            label: label.clone().into_boxed_str(),
            owner,
        })
    }
}

#[derive(Clone)]
pub(super) struct AnonymousCaptureCandidate {
    pub(super) enum_entry_storage: Option<super::enum_entry_properties::EnumEntryStorage>,
    pub(super) name: String,
    pub(super) ty: Ty,
    pub(super) shared_cell: bool,
    pub(super) source: AnonymousObjectCaptureSource,
    pub(super) delegate_storage: Option<Ty>,
    /// The candidate is a function parameter or local, not a top-level or class property.
    /// That local keeps its unqualified name inside a nested classifier that redeclares it.
    pub(super) function_local: bool,
    pub(super) receiver_label: Option<Box<str>>,
    pub(super) receiver: Option<crate::fir::FirCapturedReceiver>,
    pub(super) semantic_receiver: Option<AnonymousObjectReceiverSource>,
    /// Lexical identity of a function-local value's binding.
    pub(super) lexical_binding: Option<u32>,
    pub(super) lexical_declaration: Option<super::lexical_bindings::LexicalValueDeclaration>,
    /// Exact live checker-scope identity when this candidate is a receiver. It exists only long
    /// enough to project a direct nested anonymous object's use onto this class's capture field.
    pub(super) receiver_identity: Option<(usize, usize)>,
    /// Closure identity assigned from the recorded declaration role, not the transient scope.
    pub(super) receiver_capture: Option<u32>,
    pub(super) receiver_role: Option<super::ReceiverDeclarationRole>,
}

pub(super) struct ReceiverCaptureUses<'a> {
    pub(super) mark: usize,
    pub(super) extension: Option<Span>,
    pub(super) forwarded: &'a super::receiver_uses::ReceiverUseSites,
}

fn receiver_capture_source(
    class_receiver: bool,
    current: bool,
    depth: u32,
) -> AnonymousObjectCaptureSource {
    if class_receiver {
        AnonymousObjectCaptureSource::EnclosingInstance { current, depth }
    } else {
        AnonymousObjectCaptureSource::ImplicitReceiver { current, depth }
    }
}

impl Checker<'_> {
    /// Pass-1 binding ids belong to its bounded checker. A retained declaration role is the only
    /// authority for selecting that value in this checker; the refreshed id/depth are live operands.
    /// The original logical capture family was anchored at publication and must not be retagged.
    pub(super) fn refresh_published_lexical_captures(
        &mut self,
        scope: &CheckerScope<'_>,
        captures: &mut [AnonymousObjectCapture],
        span: Span,
    ) -> bool {
        for capture in captures {
            let Some(published) = capture.lexical_binding else {
                continue;
            };
            // A forwarded class-storage capture embeds the same published value id. Retarget
            // that id with the declaration; leave receiver and entry storage on their own paths.
            if !matches!(
                capture.source,
                AnonymousObjectCaptureSource::LexicalValue
                    | AnonymousObjectCaptureSource::ClassStorage(_)
            ) {
                continue;
            }
            // A binding recorded in this checker already carries the live id. Refreshing it
            // would replace a proven type with whatever this visit currently knows. A published
            // id from another checker is not that binding, even when the number collides.
            if let Some((local, _)) =
                self.lexical_binding_by_identity(scope, &capture.name, published)
            {
                if capture.lexical_declaration.is_none()
                    || local.lexical_declaration == capture.lexical_declaration
                {
                    continue;
                }
            }
            let selected = capture
                .lexical_declaration
                .and_then(|declaration| self.lexical_binding_by_declaration(scope, declaration));
            let Some((name, local, depth)) = selected else {
                self.diags.internal_error(
                    span,
                    "published anonymous object capture has no matching value declaration",
                );
                return false;
            };
            let Some(identity) = local.lexical_capture_identity else {
                self.diags.internal_error(
                    span,
                    "published anonymous object value declaration has no current binding",
                );
                return false;
            };
            capture.name = name;
            capture.lexical_binding = Some(identity);
            capture.lexical_shadow_depth = depth;
            capture.ty =
                if local.is_var && (capture.shared_cell || local.delegate_storage_ty.is_some()) {
                    local.ty
                } else {
                    self.lookup_path_narrowing(
                        scope,
                        &NarrowPath::root_only(PathRoot::Value(local.flow_identity)),
                    )
                    .unwrap_or(local.ty)
                };
            capture.storage_ty = local.delegate_storage_ty;
            // The published class-storage owner stays. Only its value binding is from the
            // other checker; replacing the source with this scope's local would drop the field.
            if let AnonymousObjectCaptureSource::ClassStorage(storage) = &mut capture.source {
                if let crate::fir::ClassCaptureIdentity::Value { binding, .. } =
                    &mut storage.identity
                {
                    *binding = identity;
                }
                continue;
            }
            capture.source = match local.origin {
                ReceiverFnValueOrigin::ClassStorage(storage) => {
                    AnonymousObjectCaptureSource::ClassStorage(storage)
                }
                ReceiverFnValueOrigin::EnumEntryPropertyStorage { owner, field, .. } => {
                    AnonymousObjectCaptureSource::EnumEntryPropertyStorage { owner, field }
                }
                ReceiverFnValueOrigin::Local => AnonymousObjectCaptureSource::LexicalValue,
                ReceiverFnValueOrigin::DispatchProperty { .. }
                | ReceiverFnValueOrigin::TopLevelProperty => {
                    self.diags.internal_error(
                        span,
                        "published lexical capture selected nonlexical declaration storage",
                    );
                    return false;
                }
            };
        }
        true
    }
}

impl Checker<'_> {
    /// Whether this construction-site receiver candidate is the enclosing instance selected for
    /// the anonymous classifier's inner-super constructor. The selected delegation may have been
    /// cached before receiver-use accounting starts, so this exact semantic edge is independent of
    /// the ordinary body-use counter.
    fn selected_anonymous_super_outer_candidate(
        &self,
        declaration: DeclId,
        candidate: &AnonymousCaptureCandidate,
    ) -> bool {
        let Some(selected) = self.resolved_primary_ctor_delegations.get(&declaration) else {
            return false;
        };
        let Some(receiver) = selected.outer_receiver.as_ref() else {
            return false;
        };
        let super_outer = match &selected.target {
            super::ResolvedCtorDelegationTarget::Super {
                implicit_outer: Some(classifier),
                ..
            } => *classifier,
            _ => return false,
        };
        if let Some(stable) = receiver.classifier {
            let Some(classifier) = self
                .resolved_index
                .and_then(|index| index.classifier_header(stable))
                .map(|header| header.classifier)
            else {
                return false;
            };
            if classifier != super_outer {
                return false;
            }
        }
        let Some(AnonymousObjectReceiverSource::EnclosingInstance { .. }) =
            candidate.semantic_receiver
        else {
            return false;
        };
        candidate.ty == receiver.ty
            && candidate.receiver_role
                == Some(super::ReceiverDeclarationRole::EnclosingClass(super_outer))
    }

    pub(super) fn keep_anonymous_receiver(
        &self,
        declaration: DeclId,
        candidate: &AnonymousCaptureCandidate,
        receiver_identity: (usize, usize),
        uses: ReceiverCaptureUses<'_>,
        finalized: &[AnonymousObjectCapture],
    ) -> bool {
        let semantically_used = self
            .implicit_receiver_identity_uses
            .first_use_since_excluding(
                uses.mark,
                receiver_identity,
                uses.extension,
                uses.forwarded,
            )
            != usize::MAX;
        semantically_used
            || self.selected_anonymous_super_outer_candidate(declaration, candidate)
            || finalized
                .iter()
                .any(|capture| capture.name == candidate.name && capture.source == candidate.source)
    }

    pub(super) fn owner_receiver_capture_field(
        &self,
        declaration: DeclId,
        identity: (usize, usize),
    ) -> Option<(DeclId, u32)> {
        self.anonymous_lexical_scope
            .owners
            .get(&declaration)
            .filter(|owner| !self.constructor_receiver_frames.contains_active(**owner))
            .and_then(|owner| {
                self.anonymous_receiver_capture_fields
                    .get(owner)
                    .and_then(|fields| fields.get(&identity))
                    .map(|field| (*owner, *field))
            })
    }

    pub(super) fn refresh_anonymous_receiver_capture_fields(
        &mut self,
        declaration: DeclId,
        candidates: &[AnonymousCaptureCandidate],
    ) {
        let Some(captures) = self.discovered_anonymous_captures.get(&declaration) else {
            self.anonymous_receiver_capture_fields.remove(&declaration);
            return;
        };
        let fields = candidates
            .iter()
            .filter_map(|candidate| {
                let identity = candidate.receiver_identity?;
                let field = captures
                    .iter()
                    .position(|capture| capture.source == candidate.source)?;
                Some((
                    identity,
                    u32::try_from(field).expect("too many anonymous capture fields"),
                ))
            })
            .collect::<HashMap<_, _>>();
        if fields.is_empty() {
            self.anonymous_receiver_capture_fields.remove(&declaration);
        } else {
            self.anonymous_receiver_capture_fields
                .insert(declaration, fields);
        }
    }

    /// Receiver captures a statement-position local class may need, snapshotted before its body
    /// is checked. Each implicit rung is published through [`Checker::implicit_receiver_capture_id`]
    /// so a later superclass prefix and the enclosing field share one closure identity.
    pub(super) fn local_class_receiver_candidates(
        &mut self,
        scope: &CheckerScope<'_>,
    ) -> Vec<ObservedReceiverCapture> {
        let mut class_receiver_ordinal = 0usize;
        let implicit_receivers = self.implicit_receivers(scope);
        implicit_receivers
            .into_iter()
            // Lexical object/companion singletons are materialized from their published
            // singleton identity and are not closure captures.
            .filter_map(|receiver| {
                if receiver.receiver_depth == usize::MAX
                    || self.is_singleton_class_receiver(&receiver)
                {
                    return None;
                }
                let class_label_identity = receiver
                    .class_receiver
                    .then(|| {
                        let ordinal = class_receiver_ordinal;
                        class_receiver_ordinal += 1;
                        self.this_labels
                            .iter()
                            .enumerate()
                            .rev()
                            .filter(|(_, (_, _, is_class, _))| *is_class)
                            .nth(ordinal)
                            .map(|(index, _)| super::receiver_label_identity(index))
                    })
                    .flatten();
                let label = self
                    .this_labels
                    .len()
                    .checked_sub(receiver.receiver_depth + 1)
                    .and_then(|index| self.this_labels.get(index))
                    .filter(|(_, _, is_class, _)| !*is_class)
                    .map(|(label, _, _, _)| label.clone().into_boxed_str());
                let source = receiver_capture_source(
                    receiver.class_receiver,
                    receiver.current,
                    u32::try_from(receiver.receiver_depth)
                        .expect("too many implicit receiver rungs"),
                );
                let receiver_capture = self
                    .implicit_receiver_capture_id(receiver.class_receiver, receiver.receiver_role);
                let published = self.captured_receiver(
                    scope,
                    receiver.identity,
                    receiver.extension_receiver,
                    receiver.class_receiver.then_some(receiver.ty),
                )?;
                let capture = AnonymousObjectCapture {
                    enum_entry_storage: None,
                    name: if matches!(
                        source,
                        AnonymousObjectCaptureSource::EnclosingInstance { .. }
                    ) {
                        "this$0".to_string()
                    } else if receiver.current {
                        "this$receiver".to_string()
                    } else {
                        format!("this$receiver${}", receiver.receiver_depth)
                    },
                    ty: receiver.ty,
                    shared_cell: false,
                    storage_ty: None,
                    source,
                    receiver_label: label,
                    receiver: Some(published),
                    semantic_receiver: Some(
                        if matches!(
                            source,
                            AnonymousObjectCaptureSource::EnclosingInstance { .. }
                        ) {
                            AnonymousObjectReceiverSource::EnclosingInstance {
                                current: receiver.current,
                                depth: u32::try_from(receiver.receiver_depth)
                                    .expect("too many implicit receiver rungs"),
                            }
                        } else {
                            AnonymousObjectReceiverSource::ImplicitReceiver {
                                current: receiver.current,
                                depth: u32::try_from(receiver.receiver_depth)
                                    .expect("too many implicit receiver rungs"),
                            }
                        },
                    ),
                    lexical_shadow_depth: 0,
                    lexical_binding: None,
                    lexical_declaration: None,
                    capture_dependency: None,
                    constructor_projections: Vec::new(),
                    receiver_capture,
                    receiver_role: receiver.receiver_role,
                };
                let mut identities = vec![receiver.identity];
                if let Some(identity) = class_label_identity {
                    if identity != receiver.identity {
                        identities.push(identity);
                    }
                }
                let uses_before = identities
                    .into_iter()
                    .map(|identity| {
                        (
                            identity,
                            self.implicit_receiver_identity_use_count(identity),
                        )
                    })
                    .collect();
                Some(ObservedReceiverCapture {
                    capture,
                    uses_before,
                })
            })
            .collect()
    }
}

pub(super) struct ObservedReceiverCapture {
    capture: AnonymousObjectCapture,
    uses_before: Vec<((usize, usize), usize)>,
}

/// Proven selections of one declaration, separate from the temporary full receiver inventory
/// installed while its body is checked. Method memoization survives inference revisits.
pub(super) struct LocalClassCaptureInventory {
    captures: Vec<AnonymousObjectCapture>,
    finalized: bool,
}

/// Keep one capture per semantic source. A capture already recorded for that source still
/// receives the closure id when publication of the local-class inventory ran first.
fn merge_local_receiver_capture(
    captures: &mut Vec<AnonymousObjectCapture>,
    bindings: &mut Vec<Option<u32>>,
    candidate: AnonymousObjectCapture,
) {
    if let Some(existing) = captures
        .iter_mut()
        .find(|existing| existing.same_direct_receiver(&candidate))
    {
        existing.retain_constructor_projections(&candidate.constructor_projections);
        return;
    }
    captures.push(candidate);
    bindings.push(None);
}

impl Checker<'_> {
    pub(super) fn local_class_capture_inventory(
        &self,
        declaration: DeclId,
    ) -> LocalClassCaptureInventory {
        LocalClassCaptureInventory {
            captures: self
                .discovered_local_class_captures
                .get(&declaration)
                .cloned()
                .unwrap_or_default(),
            finalized: self.finalized_local_class_captures.contains(&declaration),
        }
    }

    /// Refresh a prior proven receiver from this declaration's current lexical inventory. Source
    /// coordinates can change when constructor/default scopes are rebuilt: the recorded receiver
    /// declaration role owns the remap. Enclosing instances use their stable classifier role and
    /// remain outside the closure-id namespace.
    pub(super) fn restore_proven_local_receiver_captures(
        &self,
        established: &mut LocalClassCaptureInventory,
        candidates: &[ObservedReceiverCapture],
        captures: &mut Vec<AnonymousObjectCapture>,
        bindings: &mut Vec<Option<u32>>,
    ) {
        let established_finalized = established.finalized;
        for prior in &mut established.captures {
            let declaration_owned_receiver = matches!(
                prior.source,
                AnonymousObjectCaptureSource::ImplicitReceiver { .. }
            ) || (matches!(
                prior.source,
                AnonymousObjectCaptureSource::EnclosingInstance { .. }
            ) && prior.receiver_role.is_some());
            if !declaration_owned_receiver {
                continue;
            }
            let current =
                refreshed_local_receiver_capture(prior, candidates, established_finalized);
            // The proof remains declaration-owned, but its source operand belongs to this visit's
            // reconstructed tower. Keep established exact types for pending-type reconciliation.
            prior.source = current.source;
            prior.semantic_receiver = current.semantic_receiver;
            prior.name = current.name.clone();
            merge_local_receiver_capture(captures, bindings, current.clone());
            let selected = captures
                .iter_mut()
                .find(|capture| capture.same_direct_receiver(prior))
                .expect("the refreshed receiver was installed");
            *selected = current;
        }
    }

    /// Finish a local class's receiver captures after its body has been checked.
    ///
    /// Receivers the body read are ordered by first use. An implicit receiver the inventory held
    /// only so that check could see it, and which the body never read, is dropped: it is not a
    /// constructor parameter. The discovered-map entry is replaced with that result, or removed
    /// when nothing remains.
    pub(super) fn finalize_local_class_receiver_captures(
        &mut self,
        declaration: DeclId,
        captures: &mut Vec<AnonymousObjectCapture>,
        bindings: &mut Vec<Option<u32>>,
        receiver_candidates: Vec<ObservedReceiverCapture>,
        uses_before_body: usize,
        established: LocalClassCaptureInventory,
    ) {
        let mut used_receivers = Vec::new();
        for observed in &receiver_candidates {
            let Some(first_use) = observed
                .uses_before
                .iter()
                .filter(|(identity, before)| {
                    self.implicit_receiver_identity_use_count(*identity) > *before
                })
                .map(|(identity, _)| {
                    self.implicit_receiver_identity_uses.first_use_since(
                        uses_before_body,
                        *identity,
                        None,
                    )
                })
                .min()
            else {
                continue;
            };
            used_receivers.push((
                first_use,
                observed
                    .capture
                    .receiver_role
                    .expect("a selected receiver has declaration provenance"),
            ));
            merge_local_receiver_capture(captures, bindings, observed.capture.clone());
        }
        // An inner class is not entered as its own local-class statement, so it never publishes
        // captures of its own. Its super call reads a superclass receiver from the enclosing
        // local class. Keep that receiver here even when this class's body never mentions it.
        self.retain_receivers_read_by_nested_inner_superclasses(
            declaration,
            captures,
            bindings,
            &receiver_candidates,
        );
        // Provisional visits publish only proven selections, but cannot mark their types final.
        let provisional = self.postponed_argument_depth != 0
            || captures
                .iter()
                .any(AnonymousObjectCapture::has_undetermined_type);
        // Established fields are proven reads, not the temporary candidate overlay. A completed
        // local method never selects its receiver again during a memoized revisit.
        let mut proven_uses = established
            .captures
            .iter()
            .filter(|capture| {
                matches!(
                    capture.source,
                    AnonymousObjectCaptureSource::ImplicitReceiver { .. }
                        | AnonymousObjectCaptureSource::EnclosingInstance { .. }
                )
            })
            .map(|capture| {
                capture
                    .receiver_role
                    .expect("a proven receiver has declaration provenance")
            })
            .enumerate()
            .collect::<Vec<_>>();
        used_receivers.sort_by_key(|(position, _)| *position);
        for (_, role) in used_receivers {
            if !proven_uses.iter().any(|(_, proven)| *proven == role) {
                proven_uses.push((proven_uses.len(), role));
            }
        }
        let used_receivers = proven_uses;
        capture_field_order::order_receivers_by_first_use(
            captures,
            bindings,
            used_receivers.clone(),
        );
        // Publish only selected inputs, including on provisional visits. The full overlay was
        // needed for checking, but conserving it would give Unused a phantom constructor input.
        drop_unused_implicit_receivers(captures, bindings, &used_receivers);
        let (selected, _) = capture_field_order::reconcile(
            Some(&established.captures),
            std::mem::take(captures),
            false,
        );
        *captures = selected;
        if !provisional || established.finalized {
            self.finalized_local_class_captures.insert(declaration);
        }
        assert_eq!(
            captures.len(),
            bindings.len(),
            "local capture publication pairs every selected field with its binding identity"
        );
        if captures.is_empty() {
            self.discovered_local_class_captures.remove(&declaration);
            self.discovered_local_class_capture_bindings
                .remove(&declaration);
        } else {
            self.discovered_local_class_captures
                .insert(declaration, std::mem::take(captures));
            self.discovered_local_class_capture_bindings
                .insert(declaration, std::mem::take(bindings));
        }
    }

    /// Keep an implicit receiver a direct inner subclass's superclass constructor still needs.
    ///
    /// The inner constructor's only prefix is the enclosing instance. Lowering reads the superclass
    /// capture from that instance by closure identity, so this class has to keep the same receiver
    /// the superclass captured. A further-nested inner class reads its own enclosing class, not this
    /// one, and a non-inner subclass carries the receiver on its own constructor.
    ///
    /// The initial inventory records only the nearest receiver. A superclass can capture a further
    /// rung (`this@bar` while this class is declared in a `Scope.() ->` lambda). That closure
    /// identity is already in this declaration's receiver tower; publish that tower entry before
    /// forwarding it. The superclass coordinate is not reused: a nearer lambda receiver shifts it.
    fn retain_receivers_read_by_nested_inner_superclasses(
        &self,
        declaration: DeclId,
        captures: &mut Vec<AnonymousObjectCapture>,
        bindings: &mut Vec<Option<u32>>,
        candidates: &[ObservedReceiverCapture],
    ) {
        let crate::ast::Decl::Class(class) = self.file.decl(declaration) else {
            return;
        };
        let Some(enclosing) = self.active_classifier_internal(declaration, class) else {
            return;
        };
        let Some(statement) = self
            .file
            .local_class_decls
            .iter()
            .find_map(|(statement, owner)| (*owner == declaration).then_some(*statement))
        else {
            return;
        };
        let Some(nested) = self.file.local_class_nested.get(&statement).cloned() else {
            return;
        };
        let mut required = Vec::new();
        for nested in nested {
            let crate::ast::Decl::Class(nested_class) = self.file.decl(nested) else {
                continue;
            };
            if nested_class.inner_of.is_none() {
                continue;
            }
            let Some(nested_owner) = self.active_classifier_internal(nested, nested_class) else {
                continue;
            };
            if nested_owner.nested_owner() != Some(enclosing) {
                continue;
            }
            let Some(superclass) = self
                .applied_declared_supertype(nested_owner)
                .and_then(|supertype| supertype.kotlin_class_internal())
            else {
                continue;
            };
            let Some(superclass_captures) = self.discovered_captures_of(superclass) else {
                continue;
            };
            required.extend(superclass_captures.iter().filter_map(|capture| {
                if !matches!(
                    capture.source,
                    AnonymousObjectCaptureSource::ImplicitReceiver { .. }
                ) {
                    return None;
                }
                // An enclosing class instance has a field identity and is supplied by the
                // ordinary local-capture dependency path. This rule is only for a receiver rung
                // whose exact cross-class identity was published by the checker.
                let receiver = capture.receiver_capture?;
                Some((receiver, capture.capture_dependency))
            }));
        }
        for (receiver, dependency) in required {
            if !captures
                .iter()
                .any(|local| local.receiver_capture == Some(receiver))
            {
                let published = candidates
                    .iter()
                    .find(|candidate| candidate.capture.receiver_capture == Some(receiver))
                    .expect(
                        "an enclosing local class's receiver tower contains the identity its \
                         inner subclass forwards",
                    );
                merge_local_receiver_capture(captures, bindings, published.capture.clone());
            }
            let local = captures
                .iter_mut()
                .find(|local| local.receiver_capture == Some(receiver))
                .expect(
                    "an enclosing local class publishes the receiver identity required by its \
                     inner subclass",
                );
            let dependency =
                dependency.unwrap_or(crate::fir::ClassCaptureIdentity::Receiver(receiver));
            if let Some(existing) = local.capture_dependency {
                assert_eq!(
                    existing, dependency,
                    "one receiver identity cannot forward two closure fields"
                );
            } else {
                local.capture_dependency = Some(dependency);
            }
        }
    }

    fn discovered_captures_of(
        &self,
        owner: crate::types::TypeName,
    ) -> Option<&Vec<AnonymousObjectCapture>> {
        let declaration =
            self.discovered_local_class_captures
                .keys()
                .copied()
                .find(|declaration| {
                    matches!(
                        self.file.decl(*declaration),
                        crate::ast::Decl::Class(class)
                            if self.active_classifier_internal(*declaration, class) == Some(owner)
                    )
                })?;
        self.discovered_local_class_captures.get(&declaration)
    }
}

fn refreshed_local_receiver_capture(
    prior: &AnonymousObjectCapture,
    candidates: &[ObservedReceiverCapture],
    established_finalized: bool,
) -> AnonymousObjectCapture {
    let role = prior
        .receiver_role
        .expect("a proven implicit receiver has recorded declaration provenance");
    let Some(mut current) = candidates
        .iter()
        .find(|candidate| candidate.capture.receiver_role == Some(role))
        .map(|candidate| candidate.capture.clone())
    else {
        assert!(
            established_finalized,
            "a provisional local-class receiver remains in its declaration's lexical tower"
        );
        // A memoized revisit may not reconstruct an already-completed inline call's transient
        // receiver scope. The finalized inventory is the authoritative checked decision from the
        // declaration's construction site; retain that exact role, coordinate and storage source
        // instead of matching another live receiver by depth or type.
        return prior.clone();
    };
    match prior.source {
        AnonymousObjectCaptureSource::ImplicitReceiver { .. } => {
            let identity = prior
                .receiver_capture
                .expect("a proven implicit receiver has a declaration-owned capture identity");
            assert_eq!(current.receiver_capture, Some(identity));
        }
        AnonymousObjectCaptureSource::EnclosingInstance { .. } => {
            assert_eq!(prior.receiver_capture, None);
            assert_eq!(current.receiver_capture, None);
        }
        AnonymousObjectCaptureSource::LexicalValue
        | AnonymousObjectCaptureSource::ClassStorage(_)
        | AnonymousObjectCaptureSource::EnumEntryPropertyStorage { .. } => {
            panic!("only receiver captures are refreshed")
        }
    }
    current.capture_dependency = prior.capture_dependency;
    current.retain_constructor_projections(&prior.constructor_projections);
    current
}

#[cfg(test)]
mod receiver_remap_tests {
    use super::*;
    use crate::resolve::receiver_capture_identity::ReceiverCaptureIds;
    use crate::resolve::scope::{Scope, ScopeKind};

    fn receiver(
        identity: u32,
        role: super::super::ReceiverDeclarationRole,
        depth: u32,
    ) -> AnonymousObjectCapture {
        AnonymousObjectCapture {
            enum_entry_storage: None,
            name: "captured".into(),
            ty: Ty::obj("CaptureToken"),
            shared_cell: false,
            storage_ty: None,
            source: AnonymousObjectCaptureSource::ImplicitReceiver {
                current: depth == 0,
                depth,
            },
            receiver_label: None,
            receiver: Some(FirCapturedReceiver::Lambda(None)),
            semantic_receiver: Some(AnonymousObjectReceiverSource::ImplicitReceiver {
                current: depth == 0,
                depth,
            }),
            lexical_shadow_depth: 0,
            lexical_binding: None,
            lexical_declaration: None,
            capture_dependency: None,
            constructor_projections: Vec::new(),
            receiver_capture: Some(identity),
            receiver_role: Some(role),
        }
    }

    #[test]
    fn constructor_scope_remap_selects_identity_not_old_coordinate_or_same_type() {
        let root: Scope<'_, ()> = Scope::root();
        let source_lambda = crate::diag::Span { lo: 7, hi: 19 };
        let first = root
            .function_child(Some(Ty::obj("CaptureToken")), None, &[])
            .with_lambda_expression(source_lambda);
        let rebuilt = root
            .function_child(Some(Ty::obj("CaptureToken")), None, &[])
            .with_lambda_expression(source_lambda);
        let shifted_scope = rebuilt.child(ScopeKind::Class {
            ty: Ty::obj("CaptureHost"),
            carries_outer: true,
        });
        let first_identity = first.implicit_receivers_with_declarations()[0].2;
        let shifted_identity = shifted_scope.implicit_receivers_with_declarations()[1].2;
        assert_ne!(first_identity, shifted_identity);
        let role = first
            .implicit_receiver_role(first_identity)
            .expect("recorded source lambda");
        let shifted_role = shifted_scope
            .implicit_receiver_role(shifted_identity)
            .expect("rebuilt source lambda");
        let mut ids = ReceiverCaptureIds::default();
        let prior_id = ids.id(role);
        let shifted_id = ids.id(shifted_role);
        let mut prior = receiver(prior_id, role, 0);
        prior.capture_dependency = Some(crate::fir::ClassCaptureIdentity::Receiver(prior_id));
        let shifted = receiver(shifted_id, shifted_role, 1);
        let wrong_scope = root
            .function_child(Some(Ty::obj("CaptureToken")), None, &[])
            .with_lambda_expression(crate::diag::Span { lo: 20, hi: 32 });
        let wrong_identity = wrong_scope.implicit_receivers_with_declarations()[0].2;
        let wrong_role = wrong_scope
            .implicit_receiver_role(wrong_identity)
            .expect("distinct source lambda");
        let wrong_id = ids.id(wrong_role);
        let candidates = [
            ObservedReceiverCapture {
                capture: receiver(wrong_id, wrong_role, 0),
                uses_before: Vec::new(),
            },
            ObservedReceiverCapture {
                capture: shifted.clone(),
                uses_before: Vec::new(),
            },
        ];
        let current = refreshed_local_receiver_capture(&prior, &candidates, false);
        assert_eq!(current.receiver_capture, Some(prior_id));
        assert_eq!(current.receiver_role, Some(role));
        assert_eq!(current.source, shifted.source);
        assert_eq!(current.semantic_receiver, shifted.semantic_receiver);
        assert_eq!(current.capture_dependency, prior.capture_dependency);
        assert_eq!(current.ty, shifted.ty);
    }

    #[test]
    fn a_coordinate_without_receiver_provenance_cannot_remap_a_proven_selection() {
        let role = super::super::ReceiverDeclarationRole::Lambda {
            expression: crate::diag::Span { lo: 7, hi: 19 },
            slot: super::super::LambdaReceiverSlot::Extension,
        };
        let identity = ReceiverCaptureIds::default().id(role);
        let mut prior = receiver(identity, role, 0);
        prior.receiver_role = None;
        prior.receiver_capture = None;
        let candidate = ObservedReceiverCapture {
            capture: prior.clone(),
            uses_before: Vec::new(),
        };
        let failure = std::panic::catch_unwind(|| {
            refreshed_local_receiver_capture(&prior, &[candidate], false)
        })
        .expect_err("a matching old coordinate does not prove receiver identity");
        assert_eq!(
            failure
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| failure.downcast_ref::<&str>().copied()),
            Some("a proven implicit receiver has recorded declaration provenance")
        );
    }

    #[test]
    fn every_class_receiver_rung_is_an_enclosing_instance_not_a_closure() {
        let root: Scope<'_, ()> = Scope::root();
        let outer = root.child(ScopeKind::Class {
            ty: Ty::obj("CaptureOuter"),
            carries_outer: false,
        });
        let inner = outer.child(ScopeKind::Class {
            ty: Ty::obj("CaptureInner"),
            carries_outer: true,
        });
        let lambda = inner
            .function_child(Some(Ty::obj("CaptureToken")), None, &[])
            .with_lambda_expression(crate::diag::Span { lo: 7, hi: 19 });
        let mut ids = ReceiverCaptureIds::default();
        let classification = lambda
            .implicit_receivers_with_declarations()
            .into_iter()
            .enumerate()
            .map(|(depth, (_, _, identity, class_receiver))| {
                (
                    receiver_capture_source(class_receiver, depth == 0, depth as u32),
                    ids.capture_id(class_receiver, lambda.implicit_receiver_role(identity)),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            classification,
            vec![
                (
                    AnonymousObjectCaptureSource::ImplicitReceiver {
                        current: true,
                        depth: 0,
                    },
                    Some(0),
                ),
                (
                    AnonymousObjectCaptureSource::EnclosingInstance {
                        current: false,
                        depth: 1,
                    },
                    None,
                ),
                (
                    AnonymousObjectCaptureSource::EnclosingInstance {
                        current: false,
                        depth: 2,
                    },
                    None,
                ),
            ]
        );
    }

    #[test]
    fn a_proven_enclosing_instance_remaps_by_classifier_not_old_depth() {
        let outer = crate::types::type_name("test/CaptureOuter");
        let other = crate::types::type_name("test/OtherOuter");
        let outer_role = super::super::ReceiverDeclarationRole::EnclosingClass(outer);
        let other_role = super::super::ReceiverDeclarationRole::EnclosingClass(other);
        let mut prior = receiver(0, outer_role, 1);
        prior.source = AnonymousObjectCaptureSource::EnclosingInstance {
            current: false,
            depth: 1,
        };
        prior.semantic_receiver = Some(AnonymousObjectReceiverSource::EnclosingInstance {
            current: false,
            depth: 1,
        });
        prior.receiver_capture = None;
        let mut wrong = prior.clone();
        wrong.receiver_role = Some(other_role);
        let mut shifted = prior.clone();
        shifted.source = AnonymousObjectCaptureSource::EnclosingInstance {
            current: false,
            depth: 2,
        };
        shifted.semantic_receiver = Some(AnonymousObjectReceiverSource::EnclosingInstance {
            current: false,
            depth: 2,
        });
        let current = refreshed_local_receiver_capture(
            &prior,
            &[
                ObservedReceiverCapture {
                    capture: wrong,
                    uses_before: Vec::new(),
                },
                ObservedReceiverCapture {
                    capture: shifted.clone(),
                    uses_before: Vec::new(),
                },
            ],
            false,
        );
        assert_eq!(current.receiver_role, Some(outer_role));
        assert_eq!(current.source, shifted.source);
        assert_eq!(current.receiver_capture, None);
    }

    #[test]
    fn a_finalized_receiver_survives_a_memoized_visit_without_transient_candidates() {
        let role = super::super::ReceiverDeclarationRole::Lambda {
            expression: crate::diag::Span { lo: 7, hi: 19 },
            slot: super::super::LambdaReceiverSlot::Extension,
        };
        let identity = ReceiverCaptureIds::default().id(role);
        let mut prior = receiver(identity, role, 1);
        prior.capture_dependency = Some(crate::fir::ClassCaptureIdentity::Receiver(identity));

        assert_eq!(refreshed_local_receiver_capture(&prior, &[], true), prior);
    }
}

/// Drop an implicit receiver the local-class inventory held only so the body check could see it.
///
/// A receiver whose use count increased stays, in the field the body check already numbered.
/// One the body never read is not a constructor parameter: kotlinc omits it, and a constructor
/// reference would otherwise take the receiver as its first value. A receiver a superclass
/// constructor still requires stays too: the subclass may never read it, but it must pass it on.
pub(super) fn drop_unused_implicit_receivers(
    captures: &mut Vec<AnonymousObjectCapture>,
    bindings: &mut Vec<Option<u32>>,
    used: &[(usize, super::ReceiverDeclarationRole)],
) {
    let mut kept_captures = Vec::with_capacity(captures.len());
    let mut kept_bindings = Vec::with_capacity(bindings.len());
    for (capture, binding) in captures.drain(..).zip(bindings.drain(..)) {
        let unused_receiver = matches!(
            capture.source,
            AnonymousObjectCaptureSource::ImplicitReceiver { .. }
        ) && capture.capture_dependency.is_none()
            && capture.constructor_projections.is_empty()
            && !used
                .iter()
                .any(|(_, role)| Some(*role) == capture.receiver_role);
        if unused_receiver {
            continue;
        }
        kept_captures.push(capture);
        kept_bindings.push(binding);
    }
    *captures = kept_captures;
    *bindings = kept_bindings;
}

#[derive(Clone, Copy)]
pub(super) struct SelectedLocalCallableCaptures<'a> {
    pub(super) calls: &'a HashMap<ExprId, ResolvedCall>,
    pub(super) expressions: &'a HashMap<ExprId, ExprLowering>,
    pub(super) statements: &'a HashMap<StmtId, StmtLowering>,
    pub(super) local_operator_callables:
        &'a super::capture_field_order::SelectedLocalOperatorCallables,
    pub(super) constructor_arguments: ConstructorArgumentUses<'a>,
    pub(super) forwarded: Option<&'a ReceiverUseSites>,
}

fn expression_uses_selected_local_callable_capture(
    file: &File,
    expression: ExprId,
    name: &str,
    selected: SelectedLocalCallableCaptures<'_>,
) -> bool {
    let callable_captures_name = |statement| {
        matches!(
            selected.statements.get(&statement),
            Some(StmtLowering::LocalFunction(function))
                if function.captures.iter().any(|capture| capture.name == name)
        )
    };
    if selected
        .local_operator_callables
        .expr_local_callables(selected.calls, selected.expressions, expression)
        .into_iter()
        .any(callable_captures_name)
    {
        return true;
    }
    let mut expressions = Vec::new();
    let mut statements = Vec::new();
    file.any_child_expr(
        expression,
        &mut |child| {
            expressions.push(child);
            false
        },
        &mut |statement| {
            statements.push(statement);
            false
        },
    );
    expressions
        .into_iter()
        .any(|child| expression_uses_selected_local_callable_capture(file, child, name, selected))
        || statements.into_iter().any(|statement| {
            if selected
                .local_operator_callables
                .stmt_local_callables(selected.statements, statement)
                .into_iter()
                .any(callable_captures_name)
            {
                return true;
            }
            let mut children = Vec::new();
            file.any_child_stmt(statement, &mut |child| {
                children.push(child);
                false
            });
            children.into_iter().any(|child| {
                expression_uses_selected_local_callable_capture(file, child, name, selected)
            })
        })
}

fn anonymous_descendant_uses_selected_local_callable_capture(
    file: &File,
    mut descendants: impl Iterator<Item = DeclId>,
    name: &str,
    selected: SelectedLocalCallableCaptures<'_>,
) -> bool {
    descendants.any(|candidate| {
        anonymous_body_expressions(file, candidate, selected.constructor_arguments)
            .into_iter()
            .any(|expression| {
                expression_uses_selected_local_callable_capture(file, expression, name, selected)
            })
    })
}

pub(super) struct AnonymousCaptureRecording<'a> {
    pub(super) construction: ExprId,
    pub(super) lexical_scope: &'a AnonymousLexicalClassScope,
    pub(super) candidates: &'a [AnonymousCaptureCandidate],
    pub(super) established: Option<&'a [AnonymousObjectCapture]>,
    pub(super) preserve_missing: bool,
    pub(super) selected_local_callables: SelectedLocalCallableCaptures<'a>,
}

pub(super) fn record_anonymous_construction_captures(
    file: &File,
    recording: AnonymousCaptureRecording<'_>,
    captures: &mut HashMap<DeclId, Vec<AnonymousObjectCapture>>,
) {
    let AnonymousCaptureRecording {
        construction,
        lexical_scope,
        candidates,
        established,
        preserve_missing,
        selected_local_callables,
    } = recording;
    let Some(&declaration) = file.anonymous_object_classes.get(&construction) else {
        return;
    };
    // A forwarded argument and its nested declarations execute outside this classifier.
    // Their captures belong to the construction site, not this classifier's storage prefix.
    let descendants = || {
        anonymous_descendants(declaration, lexical_scope).filter(|candidate| {
            !selected_local_callables.forwarded.is_some_and(|forwarded| {
                forwarded.contains(ReceiverUseSite::Declaration(*candidate))
            })
        })
    };
    crate::trace_compiler!(
        "resolve",
        "anonymous capture candidates declaration={declaration:?} construction={construction:?} candidates={:?}",
        candidates
            .iter()
            .map(|candidate| (&candidate.name, candidate.ty, candidate.delegate_storage))
            .collect::<Vec<_>>(),
    );
    // Match ordinary name lookup for name-addressed captures: `visit_bindings` is innermost-first,
    // so retain the first lexical/storage candidate for each spelling. Direct receiver captures
    // are coordinate-addressed scope-tower rungs; a receiver already forwarded through class
    // storage remains name-addressed here even though it also retains its semantic coordinate for
    // a later super-argument rematerialization.
    let selected = candidates
        .iter()
        .enumerate()
        .filter(|(index, candidate)| {
            matches!(
                candidate.source,
                AnonymousObjectCaptureSource::EnclosingInstance { .. }
                    | AnonymousObjectCaptureSource::ImplicitReceiver { .. }
            ) || !candidates[..*index]
                .iter()
                .any(|earlier| earlier.name == candidate.name)
        })
        .filter(|(_, candidate)| candidate.ty != Ty::Error)
        .filter(|(_, candidate)| match candidate.source {
            // Enclosing-instance need was decided against the anonymous body's receiver uses.
            // It has no source variable name, so lexical bound/write/use filters do not apply.
            AnonymousObjectCaptureSource::EnclosingInstance { .. }
            | AnonymousObjectCaptureSource::ImplicitReceiver { .. } => true,
            AnonymousObjectCaptureSource::ClassStorage(_) if candidate.receiver.is_some() => true,
            AnonymousObjectCaptureSource::LexicalValue
            | AnonymousObjectCaptureSource::ClassStorage(_)
            | AnonymousObjectCaptureSource::EnumEntryPropertyStorage { .. } => {
                enclosing_value_visible_beside_member(
                    file,
                    declaration,
                    &candidate.name,
                    candidate.function_local,
                ) && (anonymous_descendant_uses_name(
                    file,
                    descendants(),
                    &candidate.name,
                    candidate.ty,
                    candidate.function_local,
                    selected_local_callables.constructor_arguments,
                ) || anonymous_descendant_uses_selected_local_callable_capture(
                    file,
                    descendants(),
                    &candidate.name,
                    selected_local_callables,
                ) || anonymous_descendant_writes_name(
                    file,
                    descendants(),
                    &candidate.name,
                    candidate.function_local,
                    selected_local_callables.constructor_arguments,
                ))
            }
        })
        .map(|(_, candidate)| AnonymousObjectCapture {
            enum_entry_storage: candidate.enum_entry_storage,
            name: candidate.name.clone(),
            ty: candidate.ty,
            shared_cell: candidate.shared_cell,
            storage_ty: candidate.delegate_storage,
            source: candidate.source,
            receiver_label: candidate.receiver_label.clone(),
            receiver: candidate.receiver.clone(),
            semantic_receiver: candidate.semantic_receiver,
            lexical_shadow_depth: 0,
            lexical_binding: candidate.lexical_binding,
            lexical_declaration: candidate.lexical_declaration,
            capture_dependency: None,
            constructor_projections: Vec::new(),
            receiver_capture: candidate.receiver_capture,
            receiver_role: candidate.receiver_role,
        })
        .collect::<Vec<_>>();
    crate::trace_compiler!(
        "resolve",
        "anonymous capture selection declaration={declaration:?} captures={selected:?}",
    );
    let (selected, _) = capture_field_order::reconcile(established, selected, preserve_missing);
    crate::trace_compiler!(
        "resolve",
        "anonymous captures selected declaration={declaration:?} captures={selected:?}",
    );
    captures.insert(declaration, selected);
}

/// A context-parameter receiver whose types can be published. An unresolved type is already
/// diagnosed; absence omits that capture instead of labeling it as another receiver kind.
fn published_context_receiver(
    kind: CapturedContextKind,
    types: impl IntoIterator<Item = Ty>,
    index: usize,
) -> Option<FirCapturedReceiver> {
    let Ok(types) = types
        .into_iter()
        .map(crate::fir::ResolvedTy::new)
        .collect::<Result<Vec<_>, _>>()
    else {
        return None;
    };
    Some(FirCapturedReceiver::Context {
        kind,
        types: types.into_boxed_slice(),
        index: u32::try_from(index).expect("too many context parameters"),
    })
}

/// The captured instance of the enclosing class whose receiver type is `ty`: a class scope's or a
/// member's dispatch receiver is that class's instance type.
pub(super) fn enclosing_instance(ty: Ty) -> FirCapturedReceiver {
    FirCapturedReceiver::Enclosing {
        owner: None,
        classifier: ty
            .non_null()
            .kotlin_class_internal()
            .expect("an enclosing class receiver is an instance of that class"),
    }
}

impl Checker<'_> {
    /// Validate the constructor operands against the exact published capture sources.
    /// A retained lexical identity cannot be replaced by a nearer same-named binding.
    pub(super) fn check_anonymous_capture_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        captures: &[AnonymousObjectCapture],
        span: Span,
    ) -> bool {
        for capture in captures {
            let actual = match capture.source {
                AnonymousObjectCaptureSource::EnclosingInstance { depth, .. } => {
                    // The outer-instance capture is not a scope local; the construction site's
                    // exact selected class-receiver rung supplies it.
                    self.implicit_receivers(scope)
                        .into_iter()
                        .find(|receiver| receiver.receiver_depth == depth as usize)
                        .map(|receiver| receiver.ty)
                        .unwrap_or(Ty::Error)
                }
                AnonymousObjectCaptureSource::ImplicitReceiver { depth, .. } => self
                    .implicit_receivers(scope)
                    .into_iter()
                    .find(|receiver| receiver.receiver_depth == depth as usize)
                    .map(|receiver| receiver.ty)
                    .unwrap_or(Ty::Error),
                AnonymousObjectCaptureSource::ClassStorage(_)
                | AnonymousObjectCaptureSource::EnumEntryPropertyStorage { .. } => capture.ty,
                AnonymousObjectCaptureSource::LexicalValue => {
                    let selected = match capture.lexical_binding {
                        Some(identity) => self
                            .lexical_binding_by_identity(scope, &capture.name, identity)
                            .map(|(local, _)| local),
                        // Non-local property candidates retain their certified construction-site
                        // coordinate rather than a function-local binding identity.
                        None => scope
                            .shadowed_binding(
                                Ns::Value,
                                &capture.name,
                                capture.lexical_shadow_depth as usize,
                            )
                            .and_then(|binding| binding.value())
                            .filter(|local| {
                                matches!(local.origin, ReceiverFnValueOrigin::TopLevelProperty)
                            }),
                    };
                    let Some(local) = selected else {
                        self.diags.internal_error(
                            span,
                            "anonymous object capture has no selected value binding",
                        );
                        return false;
                    };
                    local.delegate_storage_ty.unwrap_or_else(|| {
                        self.lookup_path_narrowing(
                            scope,
                            &NarrowPath::root_only(PathRoot::Value(local.flow_identity)),
                        )
                        .unwrap_or(local.ty)
                    })
                }
            };
            let expected = self.apply_postponed_call_bindings(capture.stored_ty());
            let expected = if expected.mentions_ty_param() {
                let mut bindings = crate::symbol_resolver::GSigBinds::default();
                crate::symbol_resolver::unify_ty(expected, actual, &mut bindings);
                crate::symbol_resolver::ty_subst_keep_unbound(expected, &bindings)
            } else {
                expected
            };
            self.expect_assignable(expected, actual, span, "anonymous object capture");
        }
        true
    }

    pub(super) fn check_local_class_body_with_captures(
        &mut self,
        scope: &CheckerScope<'_>,
        s: StmtId,
        d: DeclId,
        cl: &ClassDecl,
    ) {
        let receiver_candidates = self.local_class_receiver_candidates(scope);
        let mut captures = self.local_class_captures(scope, d, cl);
        let mut established = self.local_class_capture_inventory(d);
        if captures.forwarded_super_arguments.is_empty() {
            self.discovered_anonymous_super_forwards.remove(&d);
        } else {
            self.discovered_anonymous_super_forwards
                .insert(d, std::mem::take(&mut captures.forwarded_super_arguments));
        }
        self.keep_unsupported_local_class_capture(scope, &mut captures);
        let mut capture_bindings = Self::local_capture_binding_identities(&captures.values);
        self.restore_proven_local_receiver_captures(
            &mut established,
            &receiver_candidates,
            &mut captures.values,
            &mut capture_bindings,
        );
        if !captures.values.is_empty() {
            self.discovered_local_class_captures
                .insert(d, captures.values.clone());
            self.discovered_local_class_capture_bindings
                .insert(d, capture_bindings.clone());
        }
        let uses_before_body = self.implicit_receiver_identity_uses.mark();
        let saved = self.take_body_state(false);
        self.check_class(scope, cl, d);
        self.restore_body_state(saved);
        if self.discovers_captures_at_construction
            && !self.discover_anonymous_captures
            && self.local_class_has_unselected_inline_member(cl)
        {
            // Retained Pass-1 inline members are excluded from ordinary Pass-2 body selection.
            // Probe only those inline members in scratch capture-discovery mode so any receiver
            // rung they reference enters the local class's capture inventory without rechecking
            // ordinary members or duplicating diagnostics.
            let diagnostics = self.diags.diags.len();
            let prev_selected = self
                .selected_body_declarations
                .replace(crate::fx_hash::HashSet::default());
            let prev_discover = std::mem::replace(&mut self.discover_anonymous_captures, true);
            let prev_rechecks = std::mem::replace(&mut self.rechecks_completed_local_methods, true);
            let saved = self.take_body_state(false);
            self.check_class(scope, cl, d);
            self.restore_body_state(saved);
            self.rechecks_completed_local_methods = prev_rechecks;
            self.discover_anonymous_captures = prev_discover;
            self.selected_body_declarations = prev_selected;
            self.diags.diags.truncate(diagnostics);
        }
        self.extend_selected_local_dependency_captures(
            scope,
            d,
            cl,
            &mut captures.values,
            &mut capture_bindings,
        );
        self.finalize_local_class_receiver_captures(
            d,
            &mut captures.values,
            &mut capture_bindings,
            receiver_candidates,
            uses_before_body,
            established,
        );
        self.publish_local_class_capture_layout(scope, s, d, cl);
    }

    fn local_class_has_unselected_inline_member(&self, cl: &ClassDecl) -> bool {
        let Some(selected) = self.selected_body_declarations.as_ref() else {
            return false;
        };
        cl.methods
            .iter()
            .any(|method| method.is_inline() && !selected.contains(&method.span))
            || cl.body_props.iter().any(|property| {
                (property.getter_inline
                    && property
                        .getter
                        .as_ref()
                        .is_some_and(|body| !self.should_check_selected_fun_body(body)))
                    || property
                        .setter
                        .as_ref()
                        .filter(|setter| setter.is_inline)
                        .and_then(|setter| setter.body.as_ref())
                        .is_some_and(|body| !self.should_check_selected_fun_body(body))
            })
    }
}

/// Walk every file for anonymous-object captures. A syntax error keeps the file out of the header
/// inventory, and the later body check skips it. Checking it here looks up a class signature that
/// was never collected.
pub fn discover_anonymous_object_captures(
    files: &[File],
    syntax_errors: &[bool],
    syms: &mut super::SymbolTable,
) -> Vec<HashMap<DeclId, Vec<AnonymousObjectCapture>>> {
    assert_eq!(files.len(), syntax_errors.len());
    // Bracketed as a module mutation: installing capture fields and constructor parameters changes
    // the synthesized classes, and the table's derived indexes are rebuilt on `finish`. Without the
    // bracket the members are written but nothing rebuilds, so an anonymous object that captures a
    // local loses its methods entirely — `resumeWith` is absent from the emitted class and the JVM
    // raises `AbstractMethodError` at the first call.
    syms.begin_module_mutation();
    // On the CHECKER's own stack: this walks whole files through the checker, and the depth guard
    // that stops a deeply nested expression fires far later than a small caller stack runs out.
    // Every other entry into a file-wide check is reserved the same way.
    let discovered = crate::wide_stack::on_wide_stack(|| {
        let mut discovered = Vec::with_capacity(files.len());
        for (file_index, file) in files.iter().enumerate() {
            if syntax_errors[file_index] {
                discovered.push(HashMap::default());
                continue;
            }
            discovered.push(super::discover_anonymous_object_captures_at(
                file,
                file_index as u32,
                syms,
                None,
                None,
                super::SourceFragmentMode::Complete,
            ));
        }
        discovered
    });
    syms.finish_module_mutation();
    discovered
}

/// Prepare only anonymous objects owned by retained inline body units. The root/body selections
/// come from compact stable headers, so an inline declaration does not pull neighboring ordinary
/// bodies into Pass 1. A syntax-error file has no inventoried inline root to prepare.
pub(crate) fn discover_inline_anonymous_object_captures(
    files: &[File],
    syntax_errors: &[bool],
    selected_declarations: &[crate::fx_hash::HashSet<Span>],
    selected_body_declarations: &[crate::fx_hash::HashSet<Span>],
    syms: &mut super::SymbolTable,
) {
    assert_eq!(files.len(), syntax_errors.len());
    assert_eq!(files.len(), selected_declarations.len());
    assert_eq!(files.len(), selected_body_declarations.len());
    syms.begin_module_mutation();
    crate::wide_stack::on_wide_stack(|| {
        for (file_index, file) in files.iter().enumerate() {
            let declarations = &selected_declarations[file_index];
            let bodies = &selected_body_declarations[file_index];
            if syntax_errors[file_index] || declarations.is_empty() {
                continue;
            }
            super::discover_anonymous_object_captures_at(
                file,
                file_index as u32,
                syms,
                Some(declarations),
                Some(bodies),
                super::SourceFragmentMode::InlinePreparation,
            );
        }
    });
    syms.finish_module_mutation();
}

//! Property read selection and the operations over its result.
//!
//! [`Checker::select_property_read`] walks a read's scope-tower levels: the receiver's member
//! property, its member extensions, then extension properties. The rest of this boundary exposes
//! the semantic type, visibility check, and external-property identity consumed after selection.

use super::scope::PropertyPathStability;
use super::*;
use crate::kotlin_version::Quirk;
use crate::symbol_resolver::EqualCandidates;

pub(super) struct PropertyReadMemberSelection {
    pub(super) name: String,
    pub(super) ty: Ty,
    pub(super) owner: TypeName,
    pub(super) interface: bool,
    /// Selected declaration shape used only to publish the property's generic result. A source
    /// property may have no physical getter call at this use site, but its result still binds
    /// through the checked dispatch receiver.
    pub(super) publication: Option<crate::symbol_resolver::ResolvedMember>,
    pub(super) getter: Option<crate::symbol_resolver::ResolvedMember>,
    pub(super) accessor: Option<Box<crate::libraries::LibraryCallable>>,
    /// Provider-chosen field, Kotlin accessor, or Java accessor. The platform null-check names it.
    pub(super) producer: crate::libraries::PropertyProducer,
    /// Provider-published constant-value expression fact for this selected read.
    pub(super) metadata_constant_read: bool,
    pub(super) context_access: Option<Box<ResolvedPropertyAccess>>,
    pub(super) compiler_intrinsic: Option<crate::libraries::CompilerIntrinsic>,
    pub(super) compile_time_constant: Option<crate::libraries::LibraryConst>,
    pub(super) source_member: Option<crate::libraries::SourceMember>,
    pub(super) stable_declaration: Option<crate::fir::DeclarationId>,
    pub(super) access: Option<(Visibility, TypeName)>,
    /// The invisible Kotlin property a selected Java field hides (KT-56386).
    pub(super) shadowing_kotlin_property: Option<crate::symbol_resolver::ShadowingKotlinProperty>,
    /// Whether a second read through the same receiver returns the same value.
    pub(super) read_stability: PropertyPathStability,
}

pub(super) enum PropertyReadAmbiguity {
    MemberExtension,
    /// Equally specific extension properties.
    Extension(Vec<crate::libraries::PropertyInfo>),
    /// Context parameters no value in scope fills, with the declaration's source names.
    MissingContext(MissingContextParameters, Vec<String>),
    /// A checked body-local property whose declaration the module provider does not publish: an
    /// overlay and provider disagreement, never a missing context value.
    UnpublishedLocalProperty,
    /// A declaration whose context-parameter count exceeds its accessor's parameters.
    InconsistentContextPrefix,
    /// Synthetic properties of one classifier declared by different accessor methods.
    Accessors(Vec<String>),
}

impl PropertyReadSelection {
    pub(super) fn ty(&self) -> Ty {
        match self {
            Self::Member(member) => member.ty,
            Self::MemberExtension(property) => property.ty,
            Self::Extension(access, _) => access.property.ty,
        }
    }

    pub(super) fn access(&self) -> Option<(Visibility, TypeName)> {
        match self {
            Self::Member(member) => member.access,
            Self::MemberExtension(property) => Some((property.visibility, property.owner)),
            // ModuleSymbols is constructed for the current source file: it excludes private
            // extensions from every sibling file and admits the current file's declaration. Once
            // admitted, a second file-blind visibility check would reject the legal same-file read.
            Self::Extension(access, _)
                if matches!(access.property.getter.origin, Origin::Module { .. })
                    && (access.property.stable_declaration.is_some()
                        || access.property.source_key.is_some()) =>
            {
                None
            }
            Self::Extension(access, _) => Some((access.property.visibility, access.property.owner)),
        }
    }

    /// Stable provider identity of the selected getter, when this is a dependency declaration.
    pub(super) fn callable_identity(&self) -> Option<crate::fir::ExternalCallableId> {
        match self {
            Self::Member(member) => member
                .getter
                .as_ref()
                .and_then(|getter| getter.member.external_identity)
                .or_else(|| {
                    member
                        .accessor
                        .as_deref()
                        .and_then(|accessor| accessor.external_identity)
                }),
            Self::MemberExtension(property) => property
                .getter
                .as_ref()
                .and_then(|getter| getter.external_identity),
            Self::Extension(access, _) => access.property.getter.external_identity,
        }
    }

    /// A non-public read the visibility gate rejects. A member extension is gated on its dispatch
    /// receiver — the extension receiver is an ordinary argument — so `f.observable` inside the
    /// declaring class reads a `protected` member of `this`, not of `f`. Public reads stay visible.
    pub(super) fn hidden_from(
        &self,
        receiver: Ty,
        gate: impl FnOnce(Visibility, TypeName, Ty, Option<crate::fir::ExternalCallableId>) -> bool,
    ) -> Option<(Visibility, TypeName)> {
        let (visibility, owner) = self.access()?;
        if visibility == Visibility::Public {
            return None;
        }
        let probed = match self {
            Self::MemberExtension(property) => property.dispatch_receiver.ty,
            Self::Member(_) | Self::Extension(..) => receiver,
        };
        (!gate(visibility, owner, probed, self.callable_identity())).then_some((visibility, owner))
    }

    pub(super) fn external_property(&self) -> Option<crate::fir::ExternalPropertyId> {
        match self {
            Self::Member(member) => member
                .accessor
                .as_deref()
                .and_then(|accessor| accessor.external_property_identity),
            Self::MemberExtension(property) => property
                .getter
                .as_ref()
                .and_then(|getter| getter.external_property_identity),
            Self::Extension(access, _) => access.property.getter.external_property_identity,
        }
    }
}

impl Checker<'_> {
    pub(super) fn selected_lateinit_reference(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> Option<Option<crate::fir::DeclarationId>> {
        let (receiver, name) = match self.file.expr(expression) {
            Expr::CallableRef { receiver, name } => (*receiver, name.clone()),
            _ => return None,
        };
        let bound_to_this = match receiver {
            None => true,
            Some(receiver) => {
                matches!(self.file.expr(receiver), Expr::Name(spelling) if spelling == "this")
            }
        };
        let explicit_classifier = if !bound_to_this {
            receiver.and_then(|receiver| {
                self.callable_ref_lhs_classifier_type(scope, receiver, expression)
                    .ok()
                    .flatten()
                    .map(|(_, ty, _)| ty)
            })
        } else {
            None
        };
        let stable_is_lateinit_var = |declaration: Option<crate::fir::DeclarationId>| {
            self.resolved_index.is_none_or(|index| {
                declaration
                    .and_then(|declaration| index.declaration_header(declaration))
                    .is_some_and(|header| {
                        header.flags.has(crate::fir::DeclarationFlags::LATEINIT)
                            && header.flags.has(crate::fir::DeclarationFlags::MUTABLE)
                    })
            })
        };
        // Select the exact property-reference facet and require its stable `LATEINIT` header
        // before publishing the compiler operation; the reflective property type alone cannot
        // authorize it. Associated properties are reached through the classifier coordinate
        // (`C::p`) or a static scope (`::p`, through the top-level rung below).
        let selected_on_receiver = |this: &Self, receiver: Ty| {
            let candidates = this.callable_ref_candidates(receiver, &name);
            candidates
                .property
                .or(candidates.extension_property)
                .map(|property| property.stable_declaration)
        };
        if receiver.is_none() || bound_to_this {
            for implicit in self.implicit_receivers(scope) {
                if let Some(selected) = selected_on_receiver(self, implicit.ty) {
                    // A selected property shadows outer scopes even when it cannot supply an
                    // initialization check. The ordinary property read diagnoses that target.
                    return stable_is_lateinit_var(selected).then_some(selected);
                }
            }
        } else if receiver.is_some() {
            let associated = explicit_classifier
                .and_then(Ty::obj_internal)
                .map(|classifier| {
                    self.resolver()
                        .classifier_associated_properties(classifier, &name)
                })
                .unwrap_or_default();
            if let [property] = associated.as_slice() {
                return stable_is_lateinit_var(property.stable_declaration)
                    .then_some(property.stable_declaration);
            }
            if let Some(selected) =
                explicit_classifier.and_then(|ty| selected_on_receiver(self, ty))
            {
                return stable_is_lateinit_var(selected).then_some(selected);
            }
            return None;
        }
        let TopLevelPropertySelection::Selected(property) =
            self.select_top_level_property(scope, &name)
        else {
            return None;
        };
        let declaration = property.property.stable_declaration;
        if let Some(index) = self.resolved_index {
            let declaration = declaration?;
            let current_source = index
                .declaration_anchor(declaration)
                .is_some_and(|anchor| anchor.source.raw() == self.file_index);
            return (current_source && stable_is_lateinit_var(Some(declaration)))
                .then_some(Some(declaration));
        }
        let source = property.property.source_key?;
        let header = self.module.legacy_symbols()?.source_props.get(&source)?;
        (source.0 == self.file_index && header.is_lateinit).then_some(declaration)
    }

    /// Reject the stdlib intrinsic on a checked reference to a read-only lateinit property.
    /// A source extension may shadow it, so consume the selected extension and property target.
    pub(super) fn check_lateinit_val_intrinsic(
        &mut self,
        expression: Option<ExprId>,
        selection: &PropertyReadSelection,
        span: Span,
    ) {
        let PropertyReadSelection::Extension(access, _) = selection else {
            return;
        };
        let property = &access.property;
        let is_property_reference = |receiver: Ty| {
            !receiver.is_nullable()
                && receiver
                    .obj_internal()
                    .is_some_and(|owner| owner.matches("kotlin/reflect/KProperty0"))
                && matches!(receiver.type_args(), [projection] if matches!(projection.kind(), TyKind::StarProjection(_)))
        };
        if property.name != "isInitialized"
            || property.ty != Ty::Boolean
            || !matches!(property.getter.declaration_owner, Some(crate::types::SemanticCallableOwner::Package(owner)) if owner.matches("kotlin"))
            || !property.receiver.is_some_and(is_property_reference)
        {
            return;
        }
        let Some(Expr::Member { receiver, .. }) =
            expression.map(|expression| self.file.expr(expression))
        else {
            return;
        };
        let Some(ExprLowering::CallableReference { target, .. }) = self.expr_lowers.get(receiver)
        else {
            return;
        };
        let declaration = match target {
            CallableReferenceTarget::Property(property) => property.stable_declaration,
            CallableReferenceTarget::TopLevelProperty(property) => property.stable_declaration,
            _ => None,
        };
        if declaration
            .and_then(|declaration| self.resolved_index?.declaration_header(declaration))
            .is_some_and(|header| {
                header.flags.has(crate::fir::DeclarationFlags::LATEINIT)
                    && !header.flags.has(crate::fir::DeclarationFlags::MUTABLE)
            })
        {
            self.diags.error_named(
                span,
                crate::diag::names::LATEINIT_INTRINSIC_CALL_ON_LATEINIT_VAL,
                "This declaration cannot be called on a reference to a 'val' property.",
            );
        }
    }

    pub(super) fn select_property_read(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Ty,
        name: &str,
    ) -> Result<Option<PropertyReadSelection>, PropertyReadAmbiguity> {
        self.property_read_among(scope, receiver, name, EqualCandidates::Ambiguous)
    }

    /// [`Self::select_property_read`] for the callee of an invoke call (`name { ... }`). Releases
    /// with [`Quirk::InvokeCallTakesFirstOfAmbiguousExtensionProperties`] bind the first of
    /// several equally specific extension properties instead of reporting them.
    pub(super) fn invoke_callee_property_read(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Ty,
        name: &str,
    ) -> Result<Option<PropertyReadSelection>, PropertyReadAmbiguity> {
        let equal = if self
            .file
            .language
            .reference
            .has(Quirk::InvokeCallTakesFirstOfAmbiguousExtensionProperties)
        {
            EqualCandidates::FirstDeclared
        } else {
            EqualCandidates::Ambiguous
        };
        self.property_read_among(scope, receiver, name, equal)
    }

    fn property_read_among(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Ty,
        name: &str,
        equal: EqualCandidates,
    ) -> Result<Option<PropertyReadSelection>, PropertyReadAmbiguity> {
        // The first candidate the use site cannot see. Each later level is still asked for a
        // visible one; this is the answer only when none has it, so its access is what is reported.
        let mut invisible = None;
        let mut missing_member_context = None;
        if !crate::assignable::can_be_null(self, receiver) {
            let local = self.checked_body_local_property(receiver, name).cloned();
            if let Some(local) = local {
                let context_access =
                    self.body_local_property_context_access(scope, receiver, name, &local)?;
                return Ok(Some(PropertyReadSelection::Member(Box::new(
                    PropertyReadMemberSelection {
                        name: name.to_string(),
                        ty: self.checked_local_property_read_type(receiver, &local),
                        owner: local.owner,
                        interface: local.interface,
                        publication: None,
                        getter: None,
                        accessor: None,
                        producer: crate::libraries::PropertyProducer::KotlinAccessor,
                        metadata_constant_read: false,
                        context_access,
                        compiler_intrinsic: None,
                        compile_time_constant: None,
                        source_member: Some(local.source_member),
                        stable_declaration: local.stable_declaration,
                        access: Some((local.visibility, local.owner)),
                        shadowing_kotlin_property: None,
                        read_stability: PropertyPathStability::for_read(
                            local.read_stability,
                            receiver
                                .obj_internal()
                                .and_then(|owner| self.resolver().classifier(owner))
                                .is_some_and(|class| class.is_final()),
                            self.file.language.smart_cast_value_class_components,
                        ),
                    },
                ))));
            }
            let resolver = self.resolver();
            let declaration =
                resolver.select_member_property_applicable_where(receiver, name, |property| {
                    let context_types = property.getter.params.get(..property.context_count)?;
                    self.select_context_arguments_with_types(scope, context_types)
                        .ok()
                        .map(|_| {
                            (
                                self.receiver_property_visible(
                                    property.visibility,
                                    property.owner,
                                    receiver,
                                    property.getter.external_identity,
                                ),
                                property.context_count,
                            )
                        })
                });
            if declaration.is_none() {
                // The member exists but scope has no value for its context parameters. Lower
                // tower levels may still supply a declaration; only when none does is the
                // member's own missing context reported.
                missing_member_context = resolver
                    .select_member_property_applicable_where(receiver, name, |property| {
                        Some((true, property.context_count))
                    })
                    .and_then(|selected| selected.property)
                    .and_then(|property| self.property_context_arguments(scope, &property).err());
            }
            if let Some(selected) = declaration {
                if !selected.competing_accessors.is_empty() {
                    return Err(self.competing_accessor_ambiguity(name, &selected));
                }
                let owner = selected.owner;
                let visibility = selected.visibility;
                let shadowing_kotlin_property = selected.shadowing_kotlin_property;
                let publication = selected.read(receiver);
                let mut selected_property = selected.property;
                let inherited_ty = selected.inherited_ty;
                let checked_ty = selected_property.as_mut().and_then(|property| {
                    let checked = self.apply_checked_source_property_result(receiver, property);
                    // The checked result is the called declaration's; the value read is the
                    // fake override's, which the accessor's result is cast to.
                    if let Some(ty) = inherited_ty {
                        property.ty = ty;
                        property.getter.declared_ret = checked.or(property.getter.declared_ret);
                        property.getter.ret = ty;
                    }
                    inherited_ty.or(checked)
                });
                // A captured invariant argument is an out-projection (`Inv<out (X & Y)>`). The
                // projection is the argument, not the value a read produces: the read is the upper
                // bound, which is what exposes `X` and `Y` on `sel(Inv(A), Inv(B)).v`.
                let ty = checked_ty.unwrap_or(selected.ty).projection_read_ty();
                // Core property selection already incorporates a nearer covariant accessor override.
                // The inherited declaration still owns the physical accessor/field shape; its erased
                // return must not overwrite the selected logical property type.
                let (getter, context_access) = if let Some(declaration) = selected_property.as_ref()
                {
                    if declaration.context_count == 0 {
                        (
                            (declaration.getter_declaration.is_some()
                                || !declaration.getter.descriptor.is_empty()
                                || (declaration.getter.is_abstract
                                    && !declaration.getter.name.is_empty()
                                    && declaration.getter.name != property_getter_name(name)))
                            .then(|| {
                                let mut getter =
                                    crate::symbol_resolver::ResolvedMember::from_callable(
                                        receiver,
                                        declaration.getter.clone(),
                                        false,
                                    );
                                getter.member.stable_declaration = declaration
                                    .getter_declaration
                                    .or(declaration.stable_declaration);
                                getter
                            }),
                            None,
                        )
                    } else {
                        let context_args = self.property_context_arguments(scope, declaration)?;
                        let mut getter = crate::symbol_resolver::ResolvedMember::from_callable(
                            receiver,
                            declaration.getter.clone(),
                            false,
                        );
                        getter.member.context_count = declaration.context_count;
                        getter.member.stable_declaration = declaration
                            .getter_declaration
                            .or(declaration.stable_declaration);
                        (
                            Some(getter),
                            Some(Box::new(ResolvedPropertyAccess {
                                property: declaration.clone(),
                                context_args,
                            })),
                        )
                    }
                } else {
                    (None, None)
                };
                let member = PropertyReadSelection::Member(Box::new(PropertyReadMemberSelection {
                    name: selected_property
                        .as_ref()
                        .map_or_else(|| name.to_owned(), |declaration| declaration.name.clone()),
                    ty,
                    owner,
                    interface: selected.interface,
                    publication,
                    getter,
                    accessor: selected_property
                        .as_ref()
                        .map(|property| Box::new(property.getter.clone())),
                    producer: selected_property.as_ref().map_or(
                        crate::libraries::PropertyProducer::KotlinAccessor,
                        |property| property.producer,
                    ),
                    metadata_constant_read: selected_property
                        .as_ref()
                        .is_some_and(|property| property.metadata_constant_read),
                    context_access,
                    compiler_intrinsic: selected_property
                        .as_ref()
                        .and_then(|property| property.getter.compiler_intrinsic),
                    compile_time_constant: selected_property
                        .as_ref()
                        .and_then(|property| property.compile_time_constant.clone()),
                    source_member: selected_property
                        .as_ref()
                        .and_then(|property| property.source_member),
                    stable_declaration: selected_property
                        .as_ref()
                        .and_then(|property| property.stable_declaration),
                    access: (visibility != Visibility::Public).then_some((visibility, owner)),
                    shadowing_kotlin_property,
                    read_stability: selected_property.as_ref().map_or(
                        PropertyPathStability::Unstable,
                        |property| {
                            let receiver_final = receiver
                                .obj_internal()
                                .and_then(|owner| self.resolver().classifier(owner))
                                .is_some_and(|class| class.is_final());
                            PropertyPathStability::for_read(
                                self.libraries
                                    .member_read_stability(self.file_index, property),
                                receiver_final,
                                self.file.language.smart_cast_value_class_components,
                            )
                        },
                    ),
                }));
                // kotlinc's tower does not stop at an invisible member: a visible candidate at a
                // later level wins, and the member is reported only when no level has one.
                if self.property_read_visible(&member, receiver) {
                    return Ok(Some(member));
                }
                invisible = Some(member);
            }
            // A body-local classifier's applied supertypes are finalized on this Pass-2 lexical
            // rung, so it is not yet present in the immutable module provider borrowed by the
            // active checker. Retry only the inherited MEMBER facet through that semantic edge;
            // extension rungs remain selected against the original receiver below.
            for supertype in invisible
                .is_none()
                .then(|| self.body_local_supertypes(receiver))
                .into_iter()
                .flatten()
            {
                if let Ok(Some(selection)) = self.select_property_read(scope, supertype, name) {
                    let private = match &selection {
                        PropertyReadSelection::Member(member) => {
                            member.access.is_some_and(|(visibility, _)| {
                                !crate::symbol_resolver::member_is_inheritable(visibility)
                            })
                        }
                        PropertyReadSelection::MemberExtension(_)
                        | PropertyReadSelection::Extension(_, _) => false,
                    };
                    if private {
                        continue;
                    }
                    if matches!(selection, PropertyReadSelection::Member(_)) {
                        return Ok(Some(selection));
                    }
                }
            }
        }
        // A member extension is selected by its own declared receiver, which may admit null
        // (`val <S> S.p`), so a receiver that can be null still reaches this level.
        match self.member_extension_property(scope, receiver, name) {
            Ok(Some(property)) => {
                let member_extension = PropertyReadSelection::MemberExtension(Box::new(property));
                if self.property_read_visible(&member_extension, receiver) {
                    return Ok(Some(member_extension));
                }
                invisible.get_or_insert(member_extension);
            }
            Err(()) => return Err(PropertyReadAmbiguity::MemberExtension),
            Ok(None) => {}
        }
        // Extension properties are a lower scope-tower level than members. Do not even collect
        // them while a member declaration can win: an ambiguous or inapplicable extension family
        // cannot poison an otherwise exact member read. An invisible member does not win.
        let type_variables = self.postponed_type_variables_in(receiver);
        let resolver = self.resolver().with_type_variables(&type_variables);
        let extension = match resolver.extension_property_for_invoke(receiver, name, equal) {
            Ok(property) => property,
            Err(crate::symbol_resolver::AmbiguousExtensionProperty(candidates)) => {
                return Err(PropertyReadAmbiguity::Extension(candidates));
            }
        };
        if let Some(property) = extension {
            let context_args = self.property_context_arguments(scope, &property)?;
            let extension = PropertyReadSelection::Extension(
                Box::new(ResolvedPropertyAccess {
                    property,
                    context_args,
                }),
                (!type_variables.is_empty()).then_some(receiver),
            );
            if self.property_read_visible(&extension, receiver) {
                return Ok(Some(extension));
            }
            invisible.get_or_insert(extension);
        }
        match (invisible, missing_member_context) {
            (None, Some(missing)) => Err(missing),
            (invisible, _) => Ok(invisible),
        }
    }

    /// Whether the read's scope tower passes over the receiver's member property `name`, which
    /// the site cannot see, for a visible member extension or extension property. A write
    /// resolves its property through that same tower before it checks the setter's visibility.
    pub(super) fn invisible_member_property_yields(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Ty,
        name: &str,
    ) -> bool {
        if crate::assignable::can_be_null(self, receiver) {
            return false;
        }
        let Some(member) = self.resolver().select_member_property(receiver, name) else {
            return false;
        };
        let visible = self.receiver_property_visible(
            member.visibility,
            member.owner,
            receiver,
            member
                .property
                .as_ref()
                .and_then(|property| property.getter.external_identity),
        );
        !visible
            && matches!(
                self.select_property_read(scope, receiver, name),
                Ok(Some(
                    PropertyReadSelection::MemberExtension(_)
                        | PropertyReadSelection::Extension(..)
                ))
            )
    }

    /// Whether the site can see a read's property, a `@Suppress` of the visibility errors
    /// ignored. The read's tower passes over an invisible candidate for a visible one at a later
    /// level; the suppression only lets the invisible one stand when no level has a visible one.
    fn property_read_visible(&self, selection: &PropertyReadSelection, receiver: Ty) -> bool {
        selection
            .hidden_from(receiver, |visibility, owner, probed, callable| {
                self.receiver_property_visible(visibility, owner, probed, callable)
            })
            .is_none()
    }

    pub(super) fn hidden_property_read(
        &self,
        selection: &PropertyReadSelection,
        receiver: Ty,
    ) -> Option<(Visibility, TypeName)> {
        selection.hidden_from(receiver, |visibility, owner, probed, callable| {
            self.receiver_property_accessible(visibility, owner, probed, callable)
        })
    }

    /// The type a rejected read still contributes. A Java field keeps its declared type, so a
    /// later mismatch names that type (`actual 'Int'` beside the private-field diagnostic). Every
    /// other rejected read contributes no type. A suppressed visibility check keeps the error type:
    /// the read was not published as a successful field access.
    pub(super) fn type_of_rejected_property_read(
        &self,
        selection: &PropertyReadSelection,
        reported: bool,
    ) -> Ty {
        let keeps_type = reported
            && !self.visibility_access_suppressed()
            && matches!(
                selection,
                PropertyReadSelection::Member(member)
                    if member.producer == crate::libraries::PropertyProducer::Field
            );
        if keeps_type {
            selection.ty()
        } else {
            Ty::Error
        }
    }
}

impl Checker<'_> {
    /// The ambiguity a read reports when accessor methods of one classifier declare the same
    /// synthetic property. Candidates are listed the way kotlinc looks them up: the `isX` getter,
    /// then the `get` spellings.
    pub(super) fn competing_accessor_candidates(
        &self,
        name: &str,
        selected: &crate::symbol_resolver::SelectedMemberProperty,
    ) -> Option<Vec<String>> {
        if selected.competing_accessors.is_empty() {
            return None;
        }
        let candidates = selected
            .property
            .iter()
            .chain(&selected.competing_accessors)
            .collect::<Vec<_>>();
        Some(
            candidates
                .into_iter()
                .map(|candidate| {
                    let keyword = if candidate.setter.is_some() {
                        "var"
                    } else {
                        "val"
                    };
                    let ty = self.diagnostic_type_name(candidate.ty, &[candidate.ty]);
                    format!("{keyword} {name}: {ty}")
                })
                .collect(),
        )
    }

    pub(super) fn competing_accessor_ambiguity(
        &self,
        name: &str,
        selected: &crate::symbol_resolver::SelectedMemberProperty,
    ) -> super::PropertyReadAmbiguity {
        super::PropertyReadAmbiguity::Accessors(
            self.competing_accessor_candidates(name, selected)
                .expect("an accessor ambiguity has competing candidates"),
        )
    }

    /// The context arguments scope supplies for `property`'s context parameters. Every parameter
    /// no value fills is reported, not only the first.
    pub(super) fn property_context_arguments(
        &self,
        scope: &CheckerScope<'_>,
        property: &crate::libraries::PropertyInfo,
    ) -> Result<Vec<ResolvedContextArgument>, PropertyReadAmbiguity> {
        // Providers publish the context prefix inside the accessor's parameter list; a
        // declaration whose count exceeds it is invalid, never context-free.
        let context_types = property
            .getter
            .params
            .get(..property.context_count)
            .ok_or(PropertyReadAmbiguity::InconsistentContextPrefix)?;
        self.select_context_arguments_with_types(scope, context_types)
            .map(|arguments| {
                arguments
                    .into_iter()
                    .map(|(argument, _)| argument)
                    .collect()
            })
            .map_err(|missing| {
                PropertyReadAmbiguity::MissingContext(missing, property.context_param_names.clone())
            })
    }

    /// Report the reason a property read selected no single declaration.
    pub(super) fn report_property_read_ambiguity(
        &mut self,
        span: super::Span,
        name: &str,
        ambiguity: PropertyReadAmbiguity,
    ) {
        match ambiguity {
            PropertyReadAmbiguity::MemberExtension => self.diags.error(
                span,
                format!("overload resolution ambiguity for member '{name}'"),
            ),
            PropertyReadAmbiguity::Extension(candidates) => self
                .diags
                .report_error(span, Self::ambiguous_properties_message(&candidates)),
            PropertyReadAmbiguity::MissingContext(missing, names) => {
                self.no_context_arguments(span, &missing, &names)
            }
            PropertyReadAmbiguity::InconsistentContextPrefix => self.diags.error(
                span,
                format!("context parameters of property '{name}' exceed its accessor parameters"),
            ),
            PropertyReadAmbiguity::UnpublishedLocalProperty => self.diags.error(
                span,
                super::body_local_property_selection::unpublished_local_property_message(name),
            ),
            PropertyReadAmbiguity::Accessors(candidates) => {
                self.report_accessor_ambiguity(span, candidates)
            }
        }
    }

    pub(super) fn report_accessor_ambiguity(&mut self, span: super::Span, candidates: Vec<String>) {
        self.diags.report_error(
            span,
            crate::diagnostic_wording::overload_resolution_ambiguity(candidates),
        );
    }
}

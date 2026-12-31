//! What a `super` call may select, beyond finding the member.

use super::*;
use crate::libraries::FunctionInfo;
use crate::symbol_resolver::CallArgKind;

/// Whether a receiver spelling is a `super` qualifier: `super`, `super<T>` or `super@label`.
pub(super) fn is_super_qualifier(spelling: &str) -> bool {
    spelling == "super" || spelling.starts_with("super<") || spelling.starts_with("super@")
}

/// The declared supertypes a `super` or `super<T>` qualifier searches.
pub(super) fn super_searched_supertypes(
    declared_supertypes: &[Ty],
    super_ty: Option<&str>,
) -> Vec<Ty> {
    declared_supertypes
        .iter()
        .copied()
        .filter(|ty| {
            ty.obj_internal()
                .is_none_or(|internal| super_ty.is_none_or(|t| internal.qualifier_matches(t)))
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct ResolvedSuperCall {
    /// Exact dispatch receiver selected by `super` / `super@Label`. A labeled super may target an
    /// enclosing class instance, so the callable target alone is not enough for lowering.
    pub receiver: ImplicitReceiverSelection,
    /// The selected source qualifier, distinct from a platform-mapped invocation owner.
    pub qualifier: TypeName,
    pub owner: TypeName,
    pub name: String,
    pub params: Vec<Ty>,
    /// The `vararg` parameter's index in [`Self::params`]: each argument mapped to it is one
    /// element (`super.clear(true, "a", "b")`).
    pub vararg_index: Option<usize>,
    /// The selected declaration's own parameter types, before the call site's generic
    /// substitution. A `super` call dispatches to that declaration, so its physical signature, not
    /// the substituted one, names the method: `super.foo(r)` through `B : A<String>` calls
    /// `A.foo(T)`.
    pub physical_params: Vec<Ty>,
    /// The selected declaration's semantic parameters, unsubstituted, as its provider declares
    /// them: they tell a generic `T` parameter from a value-class one where both erase alike. A
    /// provider that publishes none leaves this unset.
    pub declared_params: Option<Box<[Ty]>>,
    pub ret: Ty,
    /// The result carries kotlinc's `EnhancedNullability`: a Java result that the selected
    /// declaration's overrides fix not-null, which a not-null boundary checks.
    pub enhanced_result: bool,
    pub physical_ret: Ty,
    /// Empty for a source signature whose descriptor is derived from the semantic parameter types.
    pub descriptor: String,
    pub interface: bool,
    /// Provider-owned physical realization of the selected semantic declaration. A JVM-default
    /// holder is an ordinary direct realization; lowering does not rediscover it from a mode or
    /// owner spelling.
    pub realization: crate::libraries::MemberRealization,
    /// Stable source declaration selected for this call. Dependency declarations leave this unset;
    /// current-compilation defaults use it to retain their exact checked default-expression owner.
    pub stable_declaration: Option<crate::fir::DeclarationId>,
    /// The dependency callable selected for this call. Source declarations leave this unset and
    /// are named by [`Self::stable_declaration`] instead. A target realizes that declaration's
    /// physical holder from this identity.
    pub external_declaration: Option<crate::fir::ExternalCallableId>,
    /// Kotlin property declaration selected by property syntax. The callable declaration above is
    /// still the exact accessor target used by FIR; editor/navigation consumers use this identity
    /// to reach the source property rather than its generated getter or setter.
    pub property_declaration: Option<crate::fir::DeclarationId>,
    /// The Kotlin property a selected Java field is hidden behind; reported by the checker only.
    pub shadowing_kotlin_property: Option<crate::symbol_resolver::ShadowingKotlinProperty>,
    pub source_member: Option<crate::libraries::SourceMember>,
    /// Exact semantic dependency property when this selection came from property syntax. The
    /// callable identity remains available for ordinary accessor calls, but checked FIR uses this
    /// declaration identity to retain property semantics through target-independent lowering.
    pub external_property: Option<crate::fir::ExternalPropertyId>,
    /// Semantic producer of a `super` property selection, used when checked FIR names the
    /// platform null-check for a narrowed value.
    pub property_producer: Option<crate::libraries::PropertyProducer>,
    /// The selected declaration is a `suspend` function, so the call is a suspension point.
    pub suspend: bool,
    /// Exact identities of the declarations the selected declaration overrides, as the member
    /// hierarchy proved them.
    pub overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
}

impl ResolvedSuperCall {
    pub(super) fn selected(
        receiver: ImplicitReceiverSelection,
        dispatch_owner: TypeName,
        interface: bool,
        member: crate::libraries::LibraryMember,
    ) -> Option<Self> {
        let realization = member.realization;
        let stable_declaration = member.stable_declaration;
        let external_declaration = member.external_identity;
        let source_member = member.source_member;
        let external_property = member.external_property_identity;
        let suspend = member.suspend();
        let enhanced_result = member
            .enhanced_result
            .marks
            .with_head(
                member.call_sig.result_enhancement == crate::libraries::ResultEnhancement::NotNull,
            )
            .head();
        let overridden_declarations = member.overridden_declarations.clone();
        let vararg_index = member.call_sig.vararg_index;
        let physical_owner = member.owner?;
        let (owner, interface) = match realization {
            // A dispatched `super` call names the supertype it is qualified with, as kotlinc's
            // `invokespecial` does, and the JVM resolves the declaration from there: an interface
            // declaration through the InterfaceMethodref search path, a class declaration inherited
            // through a class supertype through that supertype. The normalized declaration kind,
            // not its symbol-source origin, decides the shape.
            crate::libraries::MemberRealization::Dispatch
                if member.is_interface() || !interface =>
            {
                (dispatch_owner, interface)
            }
            // A class declaration reached through an interface qualifier is named on its declaring
            // class through a Methodref: `super<I>.hashCode()` calls `Object.hashCode`, which `I`
            // only inherits.
            crate::libraries::MemberRealization::Dispatch => (physical_owner, false),
            crate::libraries::MemberRealization::Direct { .. } => (physical_owner, interface),
            // The selected declaration is the platform's own: a nonvirtual call of it names the
            // declaration, and the target that realizes it applies its operation to the current
            // instance. A target that cannot realize it declines the call.
            crate::libraries::MemberRealization::Intrinsic(_) => (physical_owner, interface),
            crate::libraries::MemberRealization::RangeConstruction { .. } => return None,
        };
        Some(Self {
            receiver,
            qualifier: dispatch_owner,
            owner,
            name: member.physical_name.unwrap_or(member.name),
            params: member.params,
            vararg_index,
            physical_params: member.physical_params,
            declared_params: member.declared_params,
            ret: member.ret,
            enhanced_result,
            physical_ret: member.physical_ret,
            descriptor: member.descriptor,
            interface,
            realization,
            stable_declaration,
            external_declaration,
            property_declaration: None,
            shadowing_kotlin_property: None,
            source_member,
            external_property,
            property_producer: None,
            suspend,
            overridden_declarations,
        })
    }

    /// The setter of `super.property = value`, selected on the direct supertype `owner`. A
    /// directly realized setter is named on its declaring owner, as [`Self::selected`] names a
    /// member; an abstract or intrinsic one cannot be a super target.
    pub(super) fn selected_setter(
        receiver: ImplicitReceiverSelection,
        owner: TypeName,
        interface: bool,
        selected: crate::symbol_resolver::ResolvedPropertySetter,
        property_declaration: Option<crate::fir::DeclarationId>,
    ) -> Option<Self> {
        let callable = selected.callable;
        if callable.is_abstract {
            return None;
        }
        let realization = callable.member_realization;
        let physical_name = callable.physical_name().to_string();
        let physical_owner = match realization {
            crate::libraries::MemberRealization::Dispatch => owner,
            crate::libraries::MemberRealization::Direct { .. } => callable.owner,
            crate::libraries::MemberRealization::Intrinsic(_)
            | crate::libraries::MemberRealization::RangeConstruction { .. } => return None,
        };
        Some(Self {
            receiver,
            qualifier: owner,
            owner: physical_owner,
            name: physical_name,
            params: callable.params,
            vararg_index: None,
            physical_params: callable.physical_params,
            declared_params: callable.declared_params,
            ret: callable.ret,
            enhanced_result: callable.enhanced_result.marks.head(),
            physical_ret: callable.physical_ret,
            descriptor: callable.descriptor,
            interface,
            realization,
            stable_declaration: selected.stable_declaration,
            external_declaration: callable.external_identity,
            property_declaration,
            shadowing_kotlin_property: None,
            source_member: selected.source_member,
            external_property: callable.external_property_identity,
            property_producer: None,
            suspend: false,
            overridden_declarations: callable.overridden_declarations,
        })
    }
}

impl Checker<'_> {
    /// The receiver-stack rung a `super` spelling denotes.
    pub(super) fn super_label_index(
        &self,
        scope: &CheckerScope<'_>,
        spelling: &str,
    ) -> Option<usize> {
        let index = if let Some((_, label)) = spelling.rsplit_once('@') {
            self.this_labels
                .iter()
                .rposition(|(candidate, _, is_class, _)| *is_class && candidate == label)?
        } else {
            // An unlabeled `super` always belongs to the nearest CLASS dispatch receiver. Inside a
            // member extension, `scope.this_ty()` is the extension receiver (`fun D.foo()` sees
            // `D` as plain `this`), but `super<B>.m()` still dispatches through the containing
            // class. Use the same receiver-stack coordinate as an explicit `super@Class` spelling.
            // In the constructor arguments of an anonymous object that object does not exist
            // yet: `super` there is the enclosing class's, as `this` is.
            let mut classes = self
                .this_labels
                .iter()
                .enumerate()
                .rev()
                .filter_map(|(index, (_, _, is_class, _))| is_class.then_some(index));
            let nearest = classes.next();
            // Each anonymous object under construction has its label pushed already: skip all of
            // them, so nested constructor arguments reach the same enclosing class.
            let constructing = self
                .this_unavailable
                .then(|| classes.nth(self.constructor_receiver_frames.len().max(1) - 1))
                .flatten();
            constructing.or(nearest).or_else(|| {
                scope.this_ty().and_then(|ty| {
                    self.this_labels
                        .iter()
                        .rposition(|(_, candidate, _, _)| *candidate == ty)
                })
            })?
        };
        Some(index)
    }

    /// Select the live semantic receiver rung denoted by a `super` spelling. Bare `super` uses
    /// the nearest class dispatch receiver; `super@Label` and `super<T>@Label` use the labeled
    /// receiver-stack rung. Resolving through [`Self::resolve_this_label_receiver`] preserves the
    /// live scope-tower identity so nested objects and local classes record enclosing `super@Outer`
    /// captures accurately.
    pub(super) fn super_receiver(
        &self,
        scope: &CheckerScope<'_>,
        spelling: &str,
    ) -> Option<ImplicitReceiver> {
        let index = self.super_label_index(scope, spelling)?;
        let mut receiver = self.resolve_this_label_receiver(scope, index);
        // `resolve_this_label_receiver` returns flow-narrowed `ty` on `this` (`if (this is Sub)`).
        // `super` resolution inspects the lexical class's direct supertypes, never a subclass view.
        receiver.ty = receiver.declared_ty;
        receiver.class_receiver = true;
        Some(receiver)
    }

    /// Select the runtime receiver denoted by the `super` qualifier expression `qualifier`
    /// together with its checked selection metadata, and report the qualifier when an
    /// effectively public-API `inline` body would publish it.
    pub(super) fn super_receiver_selection(
        &mut self,
        scope: &CheckerScope<'_>,
        qualifier: ExprId,
        spelling: &str,
    ) -> Option<(ImplicitReceiver, ImplicitReceiverSelection)> {
        let rung = self.super_label_index(scope, spelling)?;
        self.report_super_from_public_inline(qualifier, rung);
        let receiver = self.super_receiver(scope, spelling)?;
        let selection = self.implicit_receiver_selection(receiver);
        Some((receiver, selection))
    }

    /// An enum entry with a declaration body is an anonymous subclass, while its source-level
    /// `this` type remains the enum. Its direct `super` target is therefore the enum declaration
    /// itself, not the enum's own `kotlin.Enum` superclass. The entry label pushed by `check_class`
    /// identifies that exact context without inventing a persistent anonymous classifier type.
    pub(super) fn enum_entry_supertype(&self, receiver: Ty) -> Option<Ty> {
        let internal = receiver.obj_internal()?;
        let class = self.resolver().classifier(internal)?;
        if class.source_file != Some(self.file_index) {
            return None;
        }
        let (entry, labelled_receiver, is_class, _) = self.this_labels.last()?;
        if *is_class || *labelled_receiver != receiver {
            return None;
        }
        let declaration = class
            .stable_declaration
            .and_then(|declaration| {
                self.active_declarations?
                    .class(self.file, declaration)
                    .map(|(_, class)| class)
            })
            .or_else(|| {
                // Whole-file legacy checks still use the parser declaration recorded during
                // collection. A bounded Pass-2 unit must never reinterpret that arena index.
                self.active_declarations.is_none().then(|| {
                    let declaration = self
                        .module
                        .legacy_symbols()?
                        .class_by_type_name(internal)?
                        .source_decl?;
                    match self.file.decl_arena.get(declaration.0 as usize)? {
                        Decl::Class(class) => Some(class),
                        Decl::Fun(_) | Decl::Property(_) => None,
                    }
                })?
            })?;
        if !declaration.is_enum() {
            return None;
        }
        declaration
            .enum_entries
            .iter()
            .any(|candidate| candidate.name == *entry)
            .then_some(receiver)
    }

    /// Select a `super[<T>].property` accessor from the current class's direct supertypes.
    ///
    /// A superclass wins before interfaces. With no superclass declaration, exactly one matching
    /// interface is required unless `<T>` names one explicitly. The selected callable is rewritten
    /// to the DIRECT supertype owner because `invokespecial` starts resolution there; the declaration
    /// may physically live farther up the hierarchy.
    ///
    /// Visibility is judged on the class instance `super` denotes, not on the supertype being
    /// searched. A protected member stays visible on that subclass instance, including from a
    /// lambda, while a private Java field on the same rung (`ArrayList.size`) does not hide the
    /// public method. A write uses the setter's own visibility, so a private setter stays
    /// unwritable.
    pub(super) fn select_super_property_accessor(
        &self,
        receiver: ImplicitReceiverSelection,
        qualifier: Option<&str>,
        name: &str,
        setter: bool,
    ) -> Option<ResolvedSuperCall> {
        let current = receiver.ty.obj_internal()?;
        self.resolver().classifier(current)?;
        let access_receiver = receiver.ty;
        let matches_qualifier =
            |owner: TypeName| qualifier.is_none_or(|qualifier| owner.qualifier_matches(qualifier));
        // `forwarder` names the delegating superclass whose forwarder of the property selected on
        // `applied_owner` the access names.
        let select = |applied_owner: Ty, interface: bool, forwarder: Option<TypeName>| {
            let owner = forwarder.or_else(|| applied_owner.obj_internal())?;
            let select_property = |property: &crate::libraries::PropertyInfo| {
                let visibility = if setter {
                    property.setter_visibility
                } else {
                    property.visibility
                };
                (property.context_count == 0).then_some((
                    self.receiver_callable_accessible(
                        visibility,
                        property.owner,
                        access_receiver,
                        if setter {
                            property
                                .setter
                                .as_ref()
                                .and_then(|setter| setter.external_identity)
                        } else {
                            property.getter.external_identity
                        },
                    ),
                    0,
                ))
            };
            let selected = if setter {
                self.resolver()
                    .select_member_property_write_applicable_where(
                        applied_owner,
                        name,
                        select_property,
                    )
            } else {
                self.resolver().select_member_property_applicable_where(
                    applied_owner,
                    name,
                    select_property,
                )
            }?;
            let access_visibility = if setter {
                selected
                    .property
                    .as_ref()
                    .map(|property| property.setter_visibility)
                    .unwrap_or(selected.visibility)
            } else {
                selected.visibility
            };
            if !self.receiver_callable_accessible(
                access_visibility,
                selected.owner,
                access_receiver,
                selected.property.as_ref().and_then(|property| {
                    if setter {
                        property
                            .setter
                            .as_ref()
                            .and_then(|setter| setter.external_identity)
                    } else {
                        property.getter.external_identity
                    }
                }),
            ) {
                return None;
            }
            let property_declaration = selected
                .property
                .as_ref()
                .and_then(|property| property.stable_declaration);
            let property_producer = selected.property.as_ref().map(|property| property.producer);
            let shadowing_kotlin_property = selected.shadowing_kotlin_property;
            if setter {
                let mut setter = selected.setter()?;
                setter.callable.is_abstract &= forwarder.is_none();
                let mut target = ResolvedSuperCall::selected_setter(
                    receiver.clone(),
                    owner,
                    interface,
                    setter,
                    property_declaration,
                )?;
                target.property_producer = property_producer;
                target.shadowing_kotlin_property = shadowing_kotlin_property;
                Some(target)
            } else {
                let member = selected.read(applied_owner)?;
                if member.member.is_abstract() && forwarder.is_none() {
                    return None;
                }
                let mut target =
                    ResolvedSuperCall::selected(receiver.clone(), owner, interface, member.member)?;
                target.property_declaration = property_declaration;
                target.property_producer = property_producer;
                target.shadowing_kotlin_property = shadowing_kotlin_property;
                Some(target)
            }
        };

        if let Some(owner) = self
            .enum_entry_supertype(receiver.ty)
            .and_then(Ty::obj_internal)
            .filter(|owner| matches_qualifier(*owner))
        {
            if let Some(target) = select(Ty::obj_name(owner), false, None) {
                return Some(target);
            }
        }

        let source = self.fed_source();
        let direct = crate::symbol_resolver::direct_supertypes(&source, receiver.ty);
        if let Some(superclass) = direct.iter().copied().find(|supertype| {
            supertype.obj_internal().is_some_and(|owner| {
                matches_qualifier(owner)
                    && source
                        .classifier(owner)
                        .is_none_or(|classifier| !classifier.is_interface())
            })
        }) {
            let declares = |class: Ty| {
                self.resolver()
                    .select_member_property_applicable_where(class, name, |_| Some((true, 0)))
                    .is_some_and(|selected| Some(selected.owner) == class.obj_internal())
            };
            let target = select(superclass, false, None).or_else(|| {
                self.delegated_super_member(superclass, declares, |interface| {
                    select(interface, false, superclass.obj_internal())
                })
            });
            if target.is_some() {
                return target;
            }
        }
        let matches = direct
            .into_iter()
            .filter(|supertype| {
                supertype.obj_internal().is_some_and(|owner| {
                    matches_qualifier(owner)
                        && source
                            .classifier(owner)
                            .is_some_and(|classifier| classifier.is_interface())
                })
            })
            .filter_map(|supertype| select(supertype, true, None))
            .collect::<Vec<_>>();
        match matches.as_slice() {
            [target] => Some(target.clone()),
            _ => None,
        }
    }

    /// The getter a `super.name` read names, reporting why when it selects none.
    pub(super) fn read_super_property(
        &mut self,
        expression: ExprId,
        receiver: ImplicitReceiverSelection,
        qualifier: Option<&str>,
        name: &str,
    ) -> Option<ResolvedSuperCall> {
        let target = self.select_super_property_accessor(receiver.clone(), qualifier, name, false);
        if target.is_none() {
            self.report_unresolved_super_property_read(expression, receiver, qualifier, name);
        }
        target
    }

    /// A `super.name` read that selected no property: the abstract declaration it names is the
    /// error (`ABSTRACT_SUPER_CALL`, at the name), otherwise the property is not found.
    fn report_unresolved_super_property_read(
        &mut self,
        expression: ExprId,
        receiver: ImplicitReceiverSelection,
        qualifier: Option<&str>,
        name: &str,
    ) {
        let source = self.fed_source();
        let declared_abstract = crate::symbol_resolver::direct_supertypes(&source, receiver.ty)
            .into_iter()
            .filter(|supertype| {
                supertype
                    .obj_internal()
                    .is_some_and(|owner| qualifier.is_none_or(|q| owner.qualifier_matches(q)))
            })
            .any(|supertype| {
                self.resolver()
                    .select_member_property_applicable_where(supertype, name, |_| Some((true, 0)))
                    .and_then(|selected| selected.read(supertype))
                    .is_some_and(|member| member.member.is_abstract())
            });
        if declared_abstract {
            let span = self.member_name_span(expression, name);
            self.diags
                .report_error(span, crate::diagnostic_wording::abstract_super_call());
        } else {
            self.diags.error(
                self.span(expression),
                format!("unresolved super property '{name}'"),
            );
        }
    }

    /// The arguments of a `super` call as selection reads them, together with their types. A
    /// lambda or callable reference has no type of its own: the inherited overloads shape it, as
    /// they do for any member call.
    pub(super) fn super_call_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        name: &str,
        args: &[ExprId],
        searched: &[Ty],
        expected: Option<Ty>,
    ) -> (Vec<CallArgKind>, Vec<Ty>) {
        let arg_kinds = if !args.iter().any(|&arg| self.file.is_callable_syntax(arg)) {
            self.call_arg_kinds(scope, args)
        } else {
            let mut members: Vec<FunctionInfo> = Vec::new();
            let mut receiver = None;
            for searched_ty in super_search_types(searched) {
                for function in self.resolver().member_overloads(searched_ty, name) {
                    if !members
                        .iter()
                        .any(|existing| same_overload(existing, &function))
                    {
                        receiver.get_or_insert(searched_ty);
                        members.push(function);
                    }
                }
            }
            // `super` names an implementation, and only one the class may see.
            let (_, mut members) = partition_super_visibility(self, members);
            if members.iter().any(|function| !function.flags.is_abstract) {
                members.retain(|function| !function.flags.is_abstract);
            }
            if members.is_empty() {
                // Nothing shapes them: each is checked as written, so its own errors are reported.
                self.arg_tys(scope, args);
                self.call_arg_kinds(scope, args)
            } else {
                let type_args = self.resolved_explicit_type_args(scope, call);
                self.provider_member_lambda_arg_kinds(
                    scope,
                    call,
                    ProviderMemberFamily {
                        result_constraint: CallResultConstraint::direct(expected),
                        receiver: receiver.unwrap_or_else(|| Ty::obj_name(crate::types::wk::any())),
                        members,
                    },
                    name,
                    args,
                    &type_args,
                )
            }
        };
        let arg_tys = arg_kinds.iter().map(CallArgKind::ty).collect();
        (arg_kinds, arg_tys)
    }

    /// Refuse a `super` call to a `suspend` member that dispatches on an ENCLOSING instance
    /// (`super@Outer.f()` from a nested body), at its source position.
    ///
    /// Such a call crosses a physical class boundary through a nonvirtual bridge on the outer
    /// class, and that bridge is not a suspend function: it would neither pass a continuation nor
    /// name the member's CPS descriptor, so it would not link. A super call on the current
    /// instance is an ordinary suspension point and is not refused. The project's rule for a
    /// construct it does not model is to decline the source.
    ///
    /// The refusal belongs HERE, where the target and its receiver were selected and its suspend
    /// shape is in hand; every spelling and every origin passes through this one selection.
    ///
    /// Returns whether the call was refused, so the caller stops rather than recording a target.
    pub(super) fn reject_suspend_super_call(
        &mut self,
        suspend: bool,
        receiver: &ImplicitReceiverSelection,
        span: Span,
        name: &str,
    ) -> bool {
        if !suspend || receiver.current {
            return false;
        }
        self.diags.error(
            span,
            format!("krusty: a super call to the suspend member '{name}' is not supported yet."),
        );
        true
    }

    /// A selected `super` member the subclass may call. Protected members of the supertype stay
    /// reachable: the dispatch receiver is the supertype, so the protected-receiver constraint does
    /// not apply. A private member of that supertype is not.
    pub(super) fn super_member_reachable(&self, member: &crate::libraries::LibraryMember) -> bool {
        member.owner.is_none_or(|owner| {
            self.callable_accessible(member.visibility, owner, member.external_identity)
        })
    }

    /// Source arguments are checked against the selected expect signature. Emission consumes the
    /// exact dependency body the header matcher paired with that declaration.
    pub(super) fn selected_super_function(
        &self,
        receiver: ImplicitReceiverSelection,
        qualifier: TypeName,
        interface: bool,
        member: crate::libraries::LibraryMember,
    ) -> Option<ResolvedSuperCall> {
        let Some(actual) = member
            .stable_declaration
            .and_then(|declaration| self.module.actualized_alias_callable(declaration))
        else {
            return ResolvedSuperCall::selected(receiver, qualifier, interface, member);
        };
        let dispatch_owner = actual.receiver.kotlin_class_internal()?;
        let source = self.fed_source();
        let actual_callable = source.external_callable(actual.external)?.callable;
        if actual_callable.external_identity != Some(actual.external) {
            return None;
        }
        let actual_member = crate::symbol_resolver::ResolvedMember::from_callable(
            actual.receiver,
            actual_callable,
            false,
        );
        let mut selected =
            ResolvedSuperCall::selected(receiver, dispatch_owner, interface, actual_member.member)?;
        selected.qualifier = qualifier;
        // These are the argument and result types already checked through the expect interface.
        // The implementation declaration and ABI remain the dependency provider's exact member.
        selected.params = member.params;
        selected.ret = member.ret;
        Some(selected)
    }

    pub(super) fn select_super_instance(
        &self,
        recv: Ty,
        name: &str,
        args: &[CallArgKind],
    ) -> Option<crate::libraries::LibraryMember> {
        let (candidate_receiver, mut candidates, contains_body_local) =
            self.body_local_member_overload_rung(recv, name);
        if contains_body_local {
            candidates.retain(|candidate| !candidate.flags.is_abstract);
            return self
                .resolver()
                .select_receiver_callable_from_candidates(
                    candidate_receiver,
                    name,
                    args,
                    &[],
                    candidates,
                )
                .map(|selected| selected.member)
                .filter(|member| self.super_member_reachable(member));
        }
        if let Some(selected) = self.resolver().select_super_instance(recv, name, args) {
            return self.super_member_reachable(&selected).then_some(selected);
        }
        let declares = |class: Ty| {
            self.resolver()
                .select_symbol(
                    crate::symbol_resolver::SymRecv::Value(class),
                    name,
                    args,
                    &[],
                )
                .and_then(crate::symbol_resolver::Symbol::call)
                .is_some_and(|selected| selected.member.owner == class.obj_internal())
        };
        self.delegated_super_member(recv, declares, |interface| {
            self.resolver()
                .select_symbol(
                    crate::symbol_resolver::SymRecv::Value(interface),
                    name,
                    args,
                    &[],
                )
                .and_then(crate::symbol_resolver::Symbol::call)
                .map(|selected| selected.member)
        })
        .filter(|member| self.super_member_reachable(member))
    }

    /// What `pick` answers through an interface that `recv`'s class, or else the nearest of its
    /// superclasses, implements by delegation. A delegating class declares a forwarder for each
    /// member of the interface, which is a concrete member a `super` access names. The interface is
    /// given as that class applies it.
    ///
    /// The walk ends at the first class that declares the member itself (`declares`), abstract or
    /// not: that declaration replaces any forwarder of a class above it.
    fn delegated_super_member<T>(
        &self,
        recv: Ty,
        declares: impl Fn(Ty) -> bool,
        pick: impl Fn(Ty) -> Option<T>,
    ) -> Option<T> {
        let mut current = recv.non_null();
        loop {
            if declares(current) {
                return None;
            }
            let class = self.resolver().classifier(current.obj_internal()?)?;
            let header = class.stable_declaration.and_then(|declaration| {
                self.resolved_index
                    .and_then(|index| index.classifier_header(declaration))
            });
            let source = self.fed_source();
            let supertypes = crate::symbol_resolver::direct_supertypes(&source, current);
            let mut picked = header
                .into_iter()
                .flat_map(|header| header.interface_delegations.iter())
                .filter_map(|delegation| {
                    let interface = delegation.interface.get().obj_internal();
                    supertypes
                        .iter()
                        .copied()
                        .find(|supertype| supertype.obj_internal() == interface)
                })
                .filter_map(&pick);
            if let Some(selected) = picked.next() {
                return picked.next().is_none().then_some(selected);
            }
            current = supertypes.iter().copied().find(|supertype| {
                supertype
                    .obj_internal()
                    .is_some_and(|owner| self.classifier_is_interface(owner) != Some(true))
            })?;
        }
    }

    /// A `super` call that selected no executable member. `searched` is the supertype list the
    /// resolver's qualifier already accepted. kotlinc reports an unresolved name, an invisible
    /// declaration, an abstract super call, or the argument errors of the members that do have
    /// that name.
    pub(super) fn report_failed_super_call(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        name: &str,
        searched: &[Ty],
        expected: Option<Ty>,
    ) {
        let call = call_args.call;
        let span = self.call_callee_name_span(call);
        let searched = super_search_types(searched);
        let mut overloads = Vec::new();
        for receiver in &searched {
            for function in self.resolver().member_overloads(*receiver, name) {
                let duplicate = overloads
                    .iter()
                    .any(|existing: &FunctionInfo| same_overload(existing, &function));
                if !duplicate {
                    overloads.push(function);
                }
            }
        }
        if overloads.is_empty() {
            let message = match searched.as_slice() {
                [receiver] => {
                    super::diagnostic_selection::unresolved_member_message(name, *receiver, false)
                }
                _ => crate::diagnostic_wording::unresolved_reference(name),
            };
            self.diags.report_error(span, message);
            return;
        }
        let (invisible, visible) = partition_super_visibility(self, overloads);
        if visible.is_empty() {
            for function in &invisible {
                self.reject_function_if_inaccessible(function, function.callable.owner, span);
            }
            return;
        }
        let type_args = self.resolved_explicit_type_args(scope, call);
        let arg_kinds = self.checked_call_arg_kinds(scope, call_args.args);
        let selected = selected_super_overload(
            &self.resolver(),
            name,
            &searched,
            &visible,
            &arg_kinds,
            &type_args,
        );
        let abstract_selected = selected
            .as_ref()
            .is_some_and(|member| member.member.is_abstract());
        let report_abstract =
            abstract_selected || visible.iter().all(|function| function.flags.is_abstract);
        let constraints = CallConstraints {
            type_args: &type_args,
            receiver: searched
                .first()
                .copied()
                .unwrap_or_else(|| Ty::obj_name(crate::types::wk::any())),
            expected,
        };
        if report_abstract {
            self.diags
                .report_error(span, crate::diagnostic_wording::abstract_super_call());
            // Argument errors of the selected abstract overload only. A concrete sibling is not a
            // candidate, and a member the arguments do map onto is not "inapplicable".
            let candidates = selected
                .as_ref()
                .filter(|member| member.member.is_abstract())
                .map(|member| {
                    visible
                        .iter()
                        .filter(|function| same_selected_member(function, &member.member))
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or(visible);
            self.report_super_argument_errors(scope, call_args, name, constraints, &candidates);
            return;
        }
        self.report_inapplicable_receiver_candidates(scope, call_args, name, constraints, &visible);
    }

    /// Argument diagnostics for a super call that already has its own conclusion. This does not
    /// emit NONE_APPLICABLE: an abstract member the arguments map onto is not an inapplicable
    /// overload.
    fn report_super_argument_errors(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        name: &str,
        constraints: CallConstraints<'_>,
        candidates: &[FunctionInfo],
    ) {
        let CallArgs { call, args, .. } = call_args;
        let _ = self.report_member_and_extensions_inapplicable(call, name, args, candidates)
            || self.report_inapplicable_member_mapping_error(call, name, args, candidates)
            || self
                .report_single_mapped_candidate_type_errors(
                    scope,
                    call_args,
                    name,
                    constraints,
                    candidates,
                )
                .is_some();
    }
}

fn same_overload(left: &FunctionInfo, right: &FunctionInfo) -> bool {
    (left.stable_declaration.is_some() && left.stable_declaration == right.stable_declaration)
        || (left.callable.external_identity.is_some()
            && left.callable.external_identity == right.callable.external_identity)
}

fn same_selected_member(function: &FunctionInfo, member: &crate::libraries::LibraryMember) -> bool {
    (function.stable_declaration.is_some()
        && function.stable_declaration == member.stable_declaration)
        || (function.callable.external_identity.is_some()
            && function.callable.external_identity == member.external_identity)
}

/// The overload the arguments select, including an abstract one. Abstractness of the failed call
/// is this declaration's, not a property of every visible overload.
fn selected_super_overload(
    resolver: &crate::symbol_resolver::SymbolResolver<'_>,
    name: &str,
    searched: &[Ty],
    visible: &[FunctionInfo],
    arg_kinds: &[CallArgKind],
    type_args: &[Ty],
) -> Option<crate::symbol_resolver::ResolvedMember> {
    for receiver in searched {
        let family = visible
            .iter()
            .filter(|function| {
                receiver
                    .obj_internal()
                    .is_none_or(|owner| function.callable.owner == owner)
            })
            .cloned()
            .collect::<Vec<_>>();
        if family.is_empty() {
            continue;
        }
        if let Some(selected) = resolver
            .select_receiver_callable_from_candidates(*receiver, name, arg_kinds, type_args, family)
        {
            return Some(selected);
        }
    }
    None
}

fn partition_super_visibility(
    checker: &Checker<'_>,
    overloads: Vec<crate::libraries::FunctionInfo>,
) -> (
    Vec<crate::libraries::FunctionInfo>,
    Vec<crate::libraries::FunctionInfo>,
) {
    let mut invisible = Vec::new();
    let mut visible = Vec::new();
    for function in overloads {
        if checker.callable_accessible(
            function.visibility,
            function.callable.owner,
            function.callable.external_identity,
        ) {
            visible.push(function);
        } else {
            invisible.push(function);
        }
    }
    (invisible, visible)
}

/// Supertypes a failed `super` call searches. `declared` is already restricted to the qualifier
/// the resolver bound. Implicit `Any` is the receiver only when the class declares no other
/// supertype; several declared supertypes have no single receiver type.
fn super_search_types(declared: &[Ty]) -> Vec<Ty> {
    let any = crate::types::wk::any();
    let is_any = |ty: Ty| ty.non_null().obj_internal() == Some(any);
    let explicit = declared
        .iter()
        .copied()
        .filter(|ty| !is_any(*ty))
        .collect::<Vec<_>>();
    if explicit.is_empty() {
        if declared.is_empty() {
            vec![Ty::obj_name(any)]
        } else {
            declared.to_vec()
        }
    } else {
        explicit
    }
}

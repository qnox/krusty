//! Selection of one semantic member-property declaration through an applied receiver hierarchy.

use super::{
    direct_supertypes, hierarchy_projection,
    hierarchy_projection::{override_ordered_hierarchy, AnyRung},
    inherited_property::InheritedProperties,
    member_hierarchy::declared_callables,
    member_is_inheritable, Callables, PropKind, PropertyAccess, PropertyInfo, SymbolResolver, Ty,
};
use crate::symbol_resolver::{
    member_property_read_from_declaration, member_property_write_from_declaration, ResolvedMember,
    ResolvedPropertySetter,
};
use crate::symbol_source::SymbolSource;
use crate::types::TyKind;
use crate::types::TypeName;

impl SymbolResolver<'_> {
    /// Whether a read of `property` through `recv` is stable for smart casts: a `val` with a
    /// default getter that nothing can override (an open one only through a final receiver
    /// classifier), by the same declaration facts the body check consults.
    pub(crate) fn read_permits_smart_cast(
        &self,
        file: u32,
        recv: Ty,
        property: &PropertyInfo,
        value_class_components: bool,
    ) -> bool {
        let receiver_is_final = recv
            .obj_internal()
            .and_then(|owner| self.classifier(owner))
            .is_some_and(|class| class.is_final());
        self.lib
            .member_read_stability(file, property)
            .permits(receiver_is_final, value_class_components)
    }

    /// The declared type of the member property `name` on `recv` — the property itself, with no
    /// accessor in the answer. Provider-normalized declarations precede synthetic Java bean
    /// properties; applicability stays at the use site because protected access depends on the
    /// lexical class and receiver type.
    pub fn select_member_property(&self, recv: Ty, name: &str) -> Option<SelectedMemberProperty> {
        self.select_member_property_applicable_where(recv, name, |property| {
            (property.context_count == 0).then_some((true, 0))
        })
    }

    pub(crate) fn select_member_property_where(
        &self,
        recv: Ty,
        name: &str,
    ) -> Option<SelectedMemberProperty> {
        self.select_member_property_applicable_where(recv, name, |property| {
            (property.context_count == 0).then_some((true, 0))
        })
    }

    pub(crate) fn select_member_property_applicable_where(
        &self,
        recv: Ty,
        name: &str,
        property_applicable: impl Fn(&crate::libraries::PropertyInfo) -> Option<(bool, usize)>,
    ) -> Option<SelectedMemberProperty> {
        self.select_member_property_for_access(
            recv,
            name,
            PropertyAccess::Read,
            property_applicable,
        )
    }

    /// [`Self::select_member_property_applicable_where`] for a write. Getter and setter
    /// availability are independent declaration facts, so write selection must not admit a
    /// declaration merely because its getter remains readable.
    pub(crate) fn select_member_property_write_applicable_where(
        &self,
        recv: Ty,
        name: &str,
        property_applicable: impl Fn(&crate::libraries::PropertyInfo) -> Option<(bool, usize)>,
    ) -> Option<SelectedMemberProperty> {
        self.select_member_property_for_access(
            recv,
            name,
            PropertyAccess::Write,
            property_applicable,
        )
    }

    fn select_member_property_for_access(
        &self,
        recv: Ty,
        name: &str,
        access: PropertyAccess,
        property_applicable: impl Fn(&crate::libraries::PropertyInfo) -> Option<(bool, usize)>,
    ) -> Option<SelectedMemberProperty> {
        if self.can_be_null(recv)
            || (!matches!(recv.non_null().kind(), TyKind::Intersection(_))
                && recv.kotlin_class_internal().is_none())
        {
            return None;
        }
        // Component order is the selection order. A later component's direct property must not
        // hide a property the earlier component only inherits, and a `var` overrides a `val`.
        if let Some(parts) = hierarchy_projection::intersection_components(recv) {
            return self.intersection_member_property(parts, name, access, &property_applicable);
        }
        self.select_classifier_member_property(recv, name, access, &property_applicable)
    }

    fn select_classifier_member_property(
        &self,
        recv: Ty,
        name: &str,
        access: PropertyAccess,
        property_applicable: &dyn Fn(&crate::libraries::PropertyInfo) -> Option<(bool, usize)>,
    ) -> Option<SelectedMemberProperty> {
        let mut nearer: Vec<(std::sync::Arc<crate::libraries::LibraryType>, Ty)> = Vec::new();
        let mut synthetic_fallback: Option<(SelectedMemberProperty, bool)> = None;
        let mut inaccessible_declaration: Option<SelectedMemberProperty> = None;
        let mut hiding_kotlin_property: Option<ShadowingKotlinProperty> = None;
        let mut inherited = InheritedProperties::new(&self.src);
        let hierarchy = override_ordered_hierarchy(recv, AnyRung::Nearest, |ty| {
            let shape = ty
                .kotlin_class_internal()
                .and_then(|internal| self.src.classifier_for_hierarchy(internal));
            (shape, direct_supertypes(&self.src, ty))
        });
        for (current, depth, shape) in hierarchy {
            let (Some(internal), Some(shape)) = (current.kotlin_class_internal(), shape) else {
                continue;
            };
            if inherited.overrides(current) {
                continue;
            }
            let (_, mut local_properties) =
                declared_callables(&self.src, &shape, current, name).into_parts();
            local_properties.overloads.extend(
                self.lib
                    .inherited_accessor_properties(&self.src, current, name)
                    .overloads,
            );
            local_properties.overloads.retain(|property| match access {
                PropertyAccess::Read => property.readable(),
                PropertyAccess::Write => property.write_selectable(),
            });
            if depth > 0 {
                // A private Kotlin property of a nearer supertype is not inherited, yet it still
                // hides a Java field of the same name behind it (KT-56386).
                if hiding_kotlin_property.is_none() {
                    hiding_kotlin_property = local_properties
                        .overloads
                        .iter()
                        .find(|property| {
                            property.clashes_with_java_field()
                                && !member_is_inheritable(property.visibility)
                        })
                        .map(ShadowingKotlinProperty::of);
                }
                local_properties
                    .overloads
                    .retain(|property| member_is_inheritable(property.visibility));
            }
            crate::trace_compiler!(
                "resolve",
                "member property rung receiver={recv:?} current={current:?} owner={internal} name={name} properties={:?}",
                local_properties
                    .overloads
                    .iter()
                    .map(|property| (property.owner, property.kind, property.context_count))
                    .collect::<Vec<_>>(),
            );
            let ranked = local_properties
                .overloads
                .into_iter()
                .filter(|property| property.kind == PropKind::Member && property.receiver_rank == 0)
                .filter_map(|property| {
                    property_applicable(&property).map(|priority| (priority, property))
                })
                .collect::<Vec<_>>();
            let rank = |(priority, property): &(_, crate::libraries::PropertyInfo)| {
                (*priority, !property.accessor_derived())
            };
            let best = ranked.iter().map(rank).max();
            let mut tied = ranked
                .into_iter()
                .filter(|candidate| Some(rank(candidate)) == best)
                .collect::<Vec<_>>();
            // Ordinary equal-ranked declarations retain the existing last-declaration winner
            // (for example, a mapped method realization published after its physical field).
            // Accessor-derived candidates are different declarations of one synthetic property:
            // keep their provider order and report the rest as competing candidates below.
            let local_property = match tied.first() {
                None => None,
                Some((_, property)) if property.accessor_derived() => Some(tied.remove(0)),
                Some(_) => tied.pop(),
            };
            if let Some(((accessible, _), mut property)) = local_property {
                // Two accessor methods of one classifier that declare the same synthetic property
                // (`isX()` and `getIsX()`) are competing candidates, not an override pair.
                let mut competing_accessors = Vec::<crate::libraries::PropertyInfo>::new();
                if property.accessor_derived() {
                    for (_, candidate) in tied {
                        if candidate.getter.name != property.getter.name
                            && !competing_accessors
                                .iter()
                                .any(|other| other.getter.name == candidate.getter.name)
                        {
                            competing_accessors.push(candidate);
                        }
                    }
                }
                crate::trace_compiler!(
                    "resolve",
                    "member property candidate receiver={current:?} owner={} name={name} getter={} classifier_formals={:?} declared={:?}",
                    property.owner,
                    property.getter.name,
                    shape.type_params,
                    property.ty,
                );
                // `declared_callables` already applied `current`. Reapplying classifier bindings
                // would erase a caller-owned type parameter to `Any` as an apparently unbound one.
                let declared_ty = property.ty;
                // A nearer override of a synthetic property's getter types the read. Its result
                // may still be inferred, so the selection keeps the declaration to demand it from.
                let overriding_getter = nearer.iter().find_map(|(shape, applied)| {
                    let getter = &property.getter.name;
                    declared_callables(&self.src, shape.as_ref(), *applied, getter)
                        .into_parts()
                        .0
                        .overloads
                        .into_iter()
                        .find(|function| function.semantic_params().is_empty())
                });
                let ty = overriding_getter
                    .as_ref()
                    .map_or(declared_ty, |function| function.callable.ret);
                // The read calls the override, so a covariant result needs no cast.
                if let Some(function) = &overriding_getter {
                    property.getter = function.callable.clone();
                    property.getter_declaration = function.stable_declaration;
                }
                let overriding_getter = overriding_getter.and_then(|function| {
                    Some((function.stable_declaration?, function.callable.owner))
                });
                property.ty = ty;
                property.getter.ret = ty;
                crate::trace_compiler!(
                    "resolve",
                    "member property selected receiver={current:?} owner={} name={name} ty={ty:?} visibility={:?}",
                    property.owner,
                    property.visibility,
                );
                if property.accessor_derived() && property.setter.is_none() {
                    if let Some(paired) = self
                        .lib
                        .kotlin_receiver_synthetic_setter(&self.src, recv, &property)
                    {
                        property = paired;
                        property.ty = ty;
                        property.getter.ret = ty;
                    }
                }
                let declaration = self.src.classifier_for_hierarchy(property.owner);
                let interface = declaration
                    .as_ref()
                    .is_some_and(|owner| owner.is_interface());
                let accessor_derived = property.accessor_derived();
                let declaration_receiver = declaration.as_ref().map(|declaration| {
                    Ty::obj_args_name(
                        property.owner,
                        &declaration
                            .type_params()
                            .iter()
                            .enumerate()
                            .map(|(index, parameter)| {
                                Ty::ty_param(
                                    parameter,
                                    declaration
                                        .type_param_bounds()
                                        .get(index)
                                        .and_then(|bounds| bounds.first())
                                        .copied()
                                        .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any"))),
                                )
                            })
                            .collect::<Vec<_>>(),
                    )
                });
                let selected = SelectedMemberProperty {
                    owner: property.owner,
                    declaration_receiver,
                    ty,
                    interface,
                    visibility: property.visibility,
                    shadowing_kotlin_property: shadowed_by_kotlin_property(
                        &property,
                        inaccessible_declaration.as_ref(),
                        hiding_kotlin_property,
                    ),
                    property: Some(property),
                    competing_accessors,
                    inherited_ty: None,
                    overriding_getter,
                };
                if accessor_derived {
                    synthetic_fallback.get_or_insert((selected, accessible));
                } else if accessible {
                    if depth == 0 {
                        return Some(selected);
                    }
                    // Another supertype may declare the property with a narrower type.
                    inherited.add(current, selected);
                } else if synthetic_fallback
                    .as_ref()
                    .is_some_and(|(_, accessible)| *accessible)
                {
                    return synthetic_fallback.map(|(property, _)| property);
                } else {
                    // An inaccessible Java declaration is not inherited and cannot hide an
                    // accessible semantic property from a supertype.
                    inaccessible_declaration.get_or_insert(selected);
                }
            }
            if inherited.is_empty() && shape.hidden_member_properties.contains(name) {
                return synthetic_fallback
                    .filter(|(_, accessible)| *accessible)
                    .map(|(property, _)| property)
                    .or(inaccessible_declaration);
            }
            nearer.push((shape, current));
        }
        inherited
            .into_selected(recv)
            .or_else(|| {
                synthetic_fallback
                    .filter(|(_, accessible)| *accessible)
                    .map(|(property, _)| property)
            })
            .or(inaccessible_declaration)
    }

    /// The property a value read or callable reference uses. An intersection walks each canonical
    /// component to completion; the earliest `var` wins over every `val`, and otherwise the
    /// earliest declaration wins, including one that component only inherits.
    fn intersection_member_property(
        &self,
        parts: &[Ty],
        name: &str,
        access: PropertyAccess,
        property_applicable: &dyn Fn(&crate::libraries::PropertyInfo) -> Option<(bool, usize)>,
    ) -> Option<SelectedMemberProperty> {
        let mut selected_val = None;
        for part in parts.iter().copied() {
            let Some(selected) =
                self.select_classifier_member_property(part, name, access, property_applicable)
            else {
                continue;
            };
            if selected
                .property
                .as_ref()
                .is_some_and(|property| property.setter.is_some())
            {
                return Some(selected);
            }
            if selected_val.is_none() {
                selected_val = Some(selected);
            }
        }
        selected_val
    }

    /// The reference `recv::name` to a member property, chosen among the declarations the use site
    /// can see: a Java record component's private field never hides its accessor-backed property.
    pub(crate) fn member_property_reference_where(
        &self,
        recv: Ty,
        name: &str,
        resolved: super::ResolvedPropertyRef,
        visible: impl Fn(&crate::libraries::PropertyInfo) -> bool,
    ) -> Option<super::ResolvedPropertyRef> {
        // An intersection receiver selects through its components, not one family.
        if hierarchy_projection::intersection_components(recv.non_null()).is_some() {
            return Some(resolved);
        }
        let family = self.receiver_callable_inventory(recv, name).accessible;
        let mut selected = referenced_visible_member_property(&family, &visible)?;
        if let Some(narrowed) = self.narrowed_fake_override(recv, name, &visible) {
            selected = narrowed;
        }
        super::build_property_reference_from_declaration(recv, name, &selected, family.properties())
    }

    pub(super) fn declared_member_property(
        &self,
        receiver: Ty,
        name: &str,
        callables: &crate::libraries::Callables,
    ) -> Option<crate::libraries::PropertyInfo> {
        if hierarchy_projection::intersection_components(receiver.non_null()).is_some() {
            return self
                .select_member_property(receiver, name)
                .and_then(|selected| selected.property);
        }
        super::member_property_from_callables(callables, PropertyAccess::Read)
    }

    /// The member property a reference names. Unlike a read it may carry context parameters:
    /// whether the language binds them is decided where the reference is checked.
    pub(super) fn declared_member_property_for_reference(
        &self,
        receiver: Ty,
        name: &str,
        callables: &crate::libraries::Callables,
    ) -> Option<crate::libraries::PropertyInfo> {
        if hierarchy_projection::intersection_components(receiver.non_null()).is_some() {
            return self.declared_member_property(receiver, name, callables);
        }
        self.narrowed_fake_override(receiver, name, &|_| true)
            .or_else(|| referenced_member_property_from_callables(callables))
    }

    /// The fake override of `recv.name` when it reads a narrower type than the declaration it
    /// calls, which no single listed declaration states.
    fn narrowed_fake_override(
        &self,
        recv: Ty,
        name: &str,
        visible: &dyn Fn(&crate::libraries::PropertyInfo) -> bool,
    ) -> Option<crate::libraries::PropertyInfo> {
        self.select_member_property_applicable_where(recv, name, |property| {
            (property.context_count == 0).then(|| (visible(property), 0))
        })
        .filter(|selected| selected.inherited_ty.is_some())?
        .property
    }

    pub(super) fn declared_member_property_for_write(
        &self,
        receiver: Ty,
        name: &str,
        callables: &crate::libraries::Callables,
    ) -> Option<crate::libraries::PropertyInfo> {
        if hierarchy_projection::intersection_components(receiver.non_null()).is_some() {
            return self
                .select_member_property_write_applicable_where(receiver, name, |_| Some((true, 0)))
                .and_then(|selected| selected.property);
        }
        super::member_property_from_callables(callables, PropertyAccess::Write)
    }
}

/// The member property of a family a reference names, with or without context parameters.
pub(super) fn referenced_member_property_from_callables(
    callables: &Callables,
) -> Option<PropertyInfo> {
    referenced_visible_member_property(callables, |_| true)
}

/// [`referenced_member_property_from_callables`] over the declarations the use site can see.
pub(super) fn referenced_visible_member_property(
    callables: &Callables,
    visible: impl Fn(&PropertyInfo) -> bool,
) -> Option<PropertyInfo> {
    callables
        .properties()
        .iter()
        .filter(|property| property.kind == PropKind::Member && property.readable())
        .filter(|property| visible(property))
        .min_by_key(|property| property.receiver_rank)
        .cloned()
}

/// A Kotlin property that a Java field of the same name is selected behind (KT-56386): one on a
/// nearer rung that the use site cannot see, so the scope tower continued to the field behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShadowingKotlinProperty {
    pub mutable: bool,
    pub ty: Ty,
}

impl ShadowingKotlinProperty {
    pub(crate) fn of(property: &crate::libraries::PropertyInfo) -> Self {
        Self {
            mutable: property.setter.is_some(),
            ty: property.ty,
        }
    }
}

/// The Kotlin property that `field`, a Java field, is selected behind: an invisible one of a nearer
/// rung, or a private one of a nearer supertype.
fn shadowed_by_kotlin_property(
    field: &crate::libraries::PropertyInfo,
    invisible: Option<&SelectedMemberProperty>,
    hiding: Option<ShadowingKotlinProperty>,
) -> Option<ShadowingKotlinProperty> {
    if field.producer != crate::libraries::PropertyProducer::Field || field.is_kotlin_declared() {
        return None;
    }
    invisible
        .and_then(|selected| selected.property.as_ref())
        .filter(|property| property.clashes_with_java_field())
        .map(ShadowingKotlinProperty::of)
        .or(hiding)
}

pub struct SelectedMemberProperty {
    pub owner: TypeName,
    /// Declaring classifier with its own type parameters still symbolic. The applied receiver is
    /// the lookup input, but later declaration-result publication must bind through this exact
    /// selected declaration shape instead of reconstructing it from the applied result.
    pub declaration_receiver: Option<Ty>,
    pub ty: Ty,
    pub interface: bool,
    pub visibility: crate::types::Visibility,
    /// The selected Kotlin declaration. Target storage realization remains opaque on its accessors.
    pub property: Option<PropertyInfo>,
    /// Synthetic accessor properties of the same classifier that tie with `property` through a
    /// different getter method (`isX()` and `getIsX()`). Non-empty means the read is ambiguous.
    pub competing_accessors: Vec<PropertyInfo>,
    pub shadowing_kotlin_property: Option<ShadowingKotlinProperty>,
    /// The source function overriding the selected synthetic property's getter nearer to the
    /// receiver, and the classifier declaring it.
    pub(super) overriding_getter: Option<(crate::fir::DeclarationId, TypeName)>,
    /// The type a fake override reads when it is narrower than the called declaration's own.
    pub inherited_ty: Option<Ty>,
}

impl SelectedMemberProperty {
    /// The source declaration whose signature types a read, with the classifier declaring it.
    pub(crate) fn result_declaration(&self) -> Option<(crate::fir::DeclarationId, TypeName)> {
        self.overriding_getter.or_else(|| {
            let property = self.property.as_ref()?;
            Some((property.stable_declaration?, property.owner))
        })
    }

    pub(crate) fn read(&self, receiver: Ty) -> Option<ResolvedMember> {
        self.property
            .as_ref()
            .and_then(|property| member_property_read_from_declaration(receiver, property))
    }

    pub(crate) fn setter(&self) -> Option<ResolvedPropertySetter> {
        self.property
            .as_ref()
            .and_then(member_property_write_from_declaration)
    }
}

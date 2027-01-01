//! Stable dependency declaration identities and their provider-owned JVM realizations.
//!
//! Classpath queries can discover a target declaration through a partial spelling index before its
//! complete classifier metadata is materialized. This registry interns the joined physical
//! realization and semantic declaration owner, then monotonically enriches that record; consumers
//! never repeat lookup by spelling.

use super::{
    Classpath, ExternalCallableKind, ExternalCallableRealization, ExternalPropertyRealization,
};
use crate::fx_hash::HashMap;
use crate::jvm::physical_type::declared_slot_ty;
use crate::libraries::LibraryCallable;
use crate::types::{SemanticCallableOwner, Ty, TypeName};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) struct ExternalPropertyKey {
    getter: crate::fir::ExternalCallableId,
    setter: Option<crate::fir::ExternalCallableId>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct ExternalCallableKey {
    owner: TypeName,
    name: String,
    descriptor: String,
    physical_params: Vec<Ty>,
    physical_ret: Ty,
    default_call: bool,
    kind: ExternalCallableKind,
    declaration_owner: Option<SemanticCallableOwner>,
}

pub(super) type DeclaredJavaMemberNames = HashMap<TypeName, Vec<JavaMemberParameterNames>>;

pub(super) struct JavaMemberParameterNames {
    method: String,
    descriptor: String,
    names: Vec<String>,
}

/// `callable` with physical types that name the slots its descriptor declares. A descriptor spells
/// the box of an unsigned scalar as a class (`Lkotlin/ULong;` for `ULong?`), which the declaration
/// parse reads as the scalar itself.
fn with_physical_slots(callable: &LibraryCallable) -> Cow<'_, LibraryCallable> {
    let Some((params, ret)) = crate::jvm::names::parse_method_descriptor(&callable.descriptor)
    else {
        return Cow::Borrowed(callable);
    };
    let physical_ret = declared_slot_ty(ret, callable.physical_ret);
    // Parameters the descriptor does not pair with stay as they are.
    let params = if params.len() == callable.physical_params.len() {
        params
    } else {
        Vec::new()
    };
    // Nearly every callable already names its declared slots, and is passed on as it came.
    if physical_ret == callable.physical_ret
        && params
            .iter()
            .zip(&callable.physical_params)
            .all(|(descriptor, ty)| declared_slot_ty(descriptor, *ty) == *ty)
    {
        return Cow::Borrowed(callable);
    }
    let mut callable = callable.clone();
    callable.physical_ret = physical_ret;
    for (descriptor, ty) in params.iter().zip(&mut callable.physical_params) {
        *ty = declared_slot_ty(descriptor, *ty);
    }
    Cow::Owned(callable)
}

impl Classpath {
    /// Record provider-normalized names for one exact JVM method.
    pub(in crate::jvm) fn publish_java_member_parameter_names(
        &self,
        owner: TypeName,
        method: &str,
        descriptor: &str,
        names: &[String],
    ) {
        let records = self.records();
        let mut declarations = records.declared_java_member_names.borrow_mut();
        let members = declarations.entry(owner).or_default();
        if let Some(previous) = members
            .iter()
            .find(|member| member.method == method && member.descriptor == descriptor)
        {
            assert_eq!(
                previous.names.as_slice(),
                names,
                "one method has one declaration"
            );
            return;
        }
        members.push(JavaMemberParameterNames {
            method: method.to_owned(),
            descriptor: descriptor.to_owned(),
            names: names.to_vec(),
        });
    }

    /// Parameter names previously published for a selected physical declaration. Reading this
    /// record never loads or normalizes a declaration.
    pub fn java_member_parameter_names(
        &self,
        owner: TypeName,
        method: &str,
        descriptor: &str,
    ) -> Option<Vec<String>> {
        self.records()
            .declared_java_member_names
            .borrow()
            .get(&owner)?
            .iter()
            .find(|member| member.method == method && member.descriptor == descriptor)
            .map(|member| member.names.clone())
    }

    /// Intern one provider-normalized callable and return the stable identity passed through FIR.
    /// The key joins the exact physical realization with the semantic declaration owner; neither
    /// component is a source lookup key. One JVM method can realize distinct Kotlin declarations.
    pub(crate) fn intern_external_callable(
        &self,
        callable: &LibraryCallable,
        kind: ExternalCallableKind,
        declaration_owner: Option<SemanticCallableOwner>,
    ) -> crate::fir::ExternalCallableId {
        let callable = with_physical_slots(callable);
        let callable = callable.as_ref();
        let key = ExternalCallableKey {
            owner: callable.owner,
            name: callable.physical_name().to_string(),
            descriptor: callable.descriptor.to_string(),
            physical_params: callable.physical_params.to_vec(),
            physical_ret: callable.physical_ret,
            default_call: callable.default_call,
            kind,
            declaration_owner,
        };
        // The identity table is released before the realization table is borrowed: allocation
        // below borrows them in the other order.
        let interned = self
            .records()
            .external_callable_ids
            .borrow()
            .get(&key)
            .copied();
        if let Some(identity) = interned {
            // The same physical declaration can reach this boundary first through a partial
            // spelling-indexed view and later through its complete classifier declaration. Keep
            // the stable identity, but merge the later declaration facets before returning it.
            self.enrich_external_callable(identity, callable);
            return identity;
        }
        let records = self.records();
        // The realization table is the allocation lock: another thread may have interned this
        // declaration since the lookup above, and one declaration has one identity.
        let mut callables = records.external_callables.borrow_mut();
        // Bound to a local for the same reason: the merge borrows the realization table again.
        let raced = records.external_callable_ids.borrow().get(&key).copied();
        if let Some(identity) = raced {
            drop(callables);
            self.enrich_external_callable(identity, callable);
            return identity;
        }
        let identity = crate::fir::ExternalCallableId::from_raw(
            u32::try_from(callables.len())
                .expect("too many external callable declarations for packed FIR identity"),
        );
        let mut stored = callable.clone();
        stored.external_identity = Some(identity);
        callables.push(ExternalCallableRealization {
            callable: stored,
            kind,
            declaration_owner,
            parameter_identities: Box::new([]),
            declaration_signature: None,
            dependency_callable: None,
            direct_c_function: None,
            struct_member: None,
            klib_body_companion_receiver: None,
            klib_body_type_parameters: Box::new([]),
            klib_body_declaration_modifiers: None,
            klib_body_class_contract: None,
            klib_body_accessor: None,
            klib_body_vararg_index: None,
            klib_body_parameter_defaults: None,
            declares_parameter_defaults: false,
            default_parameters: Default::default(),
            composable_parameters: Default::default(),
            synthetic_parameters: Default::default(),
            klib_compiled_function_parameters: None,
            target_scheme: None,
            companion_extension: false,
        });
        self.records()
            .external_callable_ids
            .borrow_mut()
            .insert(key, identity);
        identity
    }

    pub fn external_callable(
        &self,
        identity: crate::fir::ExternalCallableId,
    ) -> Option<ExternalCallableRealization> {
        let mut realization = self
            .records()
            .external_callables
            .borrow()
            .get(identity.raw() as usize)
            .cloned()?;
        realization.synthetic_parameters = compiled_synthetic_parameters(
            &realization.callable.descriptor,
            realization.callable.params.len(),
        );
        Some(realization)
    }

    /// Intern the semantic property declaration represented by a provider's accessor pair. The
    /// pair remains JVM-owned; callers outside this module receive only the opaque property id.
    /// When `declares_accessors` is true, the stored accessor realizations are marked as belonging
    /// to this property (matching the published accessors), unlike a JavaBean projection that
    /// reuses ordinary Java methods.
    pub(crate) fn intern_external_property(
        &self,
        name: &str,
        getter: crate::fir::ExternalCallableId,
        setter: Option<crate::fir::ExternalCallableId>,
        declares_accessors: bool,
        compile_time_constant: Option<crate::libraries::LibraryConst>,
    ) -> crate::fir::ExternalPropertyId {
        let key = ExternalPropertyKey { getter, setter };
        if let Some(identity) = self
            .records()
            .external_property_ids
            .borrow()
            .get(&key)
            .copied()
        {
            return identity;
        }
        let declares_value_class_storage = self.getter_declares_value_class_storage(getter);
        let records = self.records();
        let mut properties = records.external_properties.borrow_mut();
        if let Some(identity) = records.external_property_ids.borrow().get(&key).copied() {
            return identity;
        }
        let identity = crate::fir::ExternalPropertyId::from_raw(
            u32::try_from(properties.len())
                .expect("too many external property declarations for packed FIR identity"),
        );
        properties.push(ExternalPropertyRealization {
            name: name.to_string(),
            getter,
            setter,
            declares_value_class_storage,
            compile_time_constant,
        });
        drop(properties);
        if declares_accessors {
            let mut callables = records.external_callables.borrow_mut();
            for accessor in std::iter::once(getter).chain(setter) {
                if let Some(realization) = callables.get_mut(accessor.raw() as usize) {
                    realization.callable.external_property_identity = Some(identity);
                }
            }
        }
        records
            .external_property_ids
            .borrow_mut()
            .insert(key, identity);
        identity
    }

    /// Forget the identities of declarations whose physical owner is one of `owners`. A reused
    /// classpath whose overlay replaces a class must intern that class's declarations afresh: the
    /// next request's class can carry another constant, accessor, or signature under the same
    /// physical key. Retired realizations stay addressable by the ids already handed out.
    pub(super) fn forget_external_identities(&self, owners: &crate::fx_hash::HashSet<TypeName>) {
        {
            let records = self.records();
            let callables = records.external_callables.borrow();
            let retired = |identity: crate::fir::ExternalCallableId| {
                callables
                    .get(identity.raw() as usize)
                    .is_some_and(|realization| owners.contains(&realization.callable.owner))
            };
            self.records()
                .external_property_ids
                .borrow_mut()
                .retain(|key, _| !retired(key.getter) && !key.setter.is_some_and(retired));
        }
        self.records()
            .external_callable_ids
            .borrow_mut()
            .retain(|key, _| !owners.contains(&key.owner));
        self.records()
            .declared_java_member_names
            .borrow_mut()
            .retain(|owner, _| !owners.contains(owner));
    }

    pub fn external_property(
        &self,
        identity: crate::fir::ExternalPropertyId,
    ) -> Option<ExternalPropertyRealization> {
        self.records()
            .external_properties
            .borrow()
            .get(identity.raw() as usize)
            .cloned()
    }

    /// Publish declaration facets discovered after an exact external identity was first interned.
    /// Classifier construction and spelling-indexed callable construction are intentionally lazy and
    /// can encounter the same physical method in either order. The identity must therefore converge
    /// on the complete provider realization instead of permanently retaining the first partial view.
    pub(crate) fn enrich_external_callable(
        &self,
        identity: crate::fir::ExternalCallableId,
        callable: &LibraryCallable,
    ) {
        let records = self.records();
        let mut callables = records.external_callables.borrow_mut();
        let Some(stored) = callables.get_mut(identity.raw() as usize) else {
            return;
        };
        if stored.callable.default_realization.is_none() {
            stored.callable.default_realization = callable.default_realization.clone();
        }
        if stored.callable.nonvirtual_realization.is_none() {
            stored.callable.nonvirtual_realization = callable.nonvirtual_realization.clone();
        }
        if callable
            .overridden_call_realizations
            .iter()
            .any(|candidate| {
                !stored
                    .callable
                    .overridden_call_realizations
                    .contains(candidate)
            })
        {
            let mut candidates = stored.callable.overridden_call_realizations.to_vec();
            let additions = callable
                .overridden_call_realizations
                .iter()
                .filter(|candidate| !candidates.contains(candidate))
                .cloned()
                .collect::<Vec<_>>();
            candidates.extend(additions);
            stored.callable.overridden_call_realizations = candidates.into_boxed_slice();
        }
        if !stored.callable.inline.can_inline() && callable.inline.can_inline() {
            stored.callable.inline = callable.inline;
        }
        if stored.callable.inline_body_plan.is_none() {
            stored.callable.inline_body_plan = callable.inline_body_plan.clone();
        }
        if stored.callable.declared_ret.is_none() {
            stored.callable.declared_ret = callable.declared_ret;
            stored.callable.result_alias = callable.result_alias;
        }
        if stored.callable.generic_sig.is_none() {
            stored.callable.generic_sig = callable.generic_sig.clone();
        }
        if stored.callable.declared_params.is_none() {
            stored.callable.declared_params = callable.declared_params.clone();
        }
        if stored.callable.inline_modifiers.is_empty() && !callable.inline_modifiers.is_empty() {
            stored.callable.inline_modifiers = callable.inline_modifiers.clone();
        }
        if stored.callable.compiler_intrinsic.is_none() {
            stored.callable.compiler_intrinsic = callable.compiler_intrinsic;
        }
        if stored.callable.semantic_role.is_none() {
            stored.callable.semantic_role = callable.semantic_role;
        }
        if stored.callable.member_realization == crate::libraries::MemberRealization::Dispatch
            && callable.member_realization != crate::libraries::MemberRealization::Dispatch
        {
            stored.callable.member_realization = callable.member_realization;
        }
        // Spelling-indexed construction can intern the physical method before classifier
        // publication copies the declaration's visibility. Public is the incomplete default;
        // a later protected, private, or package-private view of the same method is the
        // declaration.
        if stored.callable.visibility == crate::types::Visibility::Public
            && callable.visibility != crate::types::Visibility::Public
        {
            stored.callable.visibility = callable.visibility;
        }
    }

    /// Attach the declaration's exact physical parameter identities after callable selection has
    /// normalized context and extension-receiver slots. The physical callable identity may be
    /// interned before its complete source facet is decoded, so this enriches that same identity;
    /// it never searches by spelling.
    /// Record that a source parameter of the interned callable `identity` declares a default.
    pub(crate) fn publish_external_callable_parameter_defaults(
        &self,
        identity: crate::fir::ExternalCallableId,
        defaults: crate::libraries::ParamFlags,
    ) {
        let records = self.records();
        let mut callables = records.external_callables.borrow_mut();
        let callable = callables
            .get_mut(identity.raw() as usize)
            .expect("parameter defaults name an interned external callable");
        callable.declares_parameter_defaults = true;
        callable.default_parameters = defaults;
    }

    /// Record which logical parameters of the interned callable `identity` are `@Composable`
    /// function types.
    pub(crate) fn publish_external_callable_composable_parameters(
        &self,
        identity: crate::fir::ExternalCallableId,
        composable: crate::libraries::ParamFlags,
    ) {
        self.records()
            .external_callables
            .borrow_mut()
            .get_mut(identity.raw() as usize)
            .expect("composable parameters name an interned external callable")
            .composable_parameters = composable;
    }

    /// Record the applier scheme the compiled declaration of the interned callable `identity`
    /// carries.
    pub(crate) fn publish_external_callable_target_scheme(
        &self,
        identity: crate::fir::ExternalCallableId,
        scheme: Box<str>,
    ) {
        self.records()
            .external_callables
            .borrow_mut()
            .get_mut(identity.raw() as usize)
            .expect("a target scheme names an interned external callable")
            .target_scheme = Some(scheme);
    }

    /// Record that the interned callable `identity` is a dependency's written
    /// `companion fun/val/var C.name`.
    pub(crate) fn publish_external_callable_companion_extension(
        &self,
        identity: crate::fir::ExternalCallableId,
    ) {
        self.records()
            .external_callables
            .borrow_mut()
            .get_mut(identity.raw() as usize)
            .expect("a companion extension names an interned external callable")
            .companion_extension = true;
    }

    pub(crate) fn publish_external_callable_parameter_identities(
        &self,
        identity: crate::fir::ExternalCallableId,
        identities: Box<[crate::fir::ResolvedParameterIdentity]>,
    ) {
        let records = self.records();
        let mut callables = records.external_callables.borrow_mut();
        let stored = callables
            .get_mut(identity.raw() as usize)
            .expect("parameter identities name an interned external callable");
        if stored.parameter_identities.is_empty() {
            stored.parameter_identities = identities;
        } else {
            assert_eq!(
                stored.parameter_identities, identities,
                "one external callable identity cannot publish conflicting parameter identities"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::type_name;

    #[test]
    fn reinterning_a_physical_callable_preserves_later_declaration_facets() {
        let cp = Classpath::new(vec![]);
        let owner = type_name("review/PhysicalOwner");
        let mut first = LibraryCallable::library(
            owner,
            "physicalOperation",
            vec![],
            Ty::obj("review/Answer"),
            Ty::obj("review/Answer"),
            "()Lreview/Answer;",
        );
        first.physical_name = Some("physicalOperation".to_string().into());
        first.overridden_call_realizations = vec![crate::libraries::OverriddenCallRealization {
            kind: crate::libraries::OverriddenCallKind::Function,
            declaration_owner: type_name("review/FunctionDeclaration"),
            physical_name: "mappedOperation".to_string(),
            descriptor: "()Ljava/lang/Object;".to_string(),
        }]
        .into_boxed_slice();
        let identity = cp.intern_external_callable(&first, ExternalCallableKind::Member, None);

        let mut enriched = first.clone();
        enriched.semantic_role = Some(crate::types::SemanticCallRole::KotlinFunctionInvoke);
        enriched.overridden_call_realizations = vec![crate::libraries::OverriddenCallRealization {
            kind: crate::libraries::OverriddenCallKind::PropertyGetter,
            declaration_owner: type_name("review/PropertyDeclaration"),
            physical_name: "mappedProperty".to_string(),
            descriptor: "()Ljava/lang/Object;".to_string(),
        }]
        .into_boxed_slice();

        assert_eq!(
            cp.intern_external_callable(&enriched, ExternalCallableKind::Member, None),
            identity
        );
        assert_eq!(
            cp.external_callable(identity)
                .expect("the stable callable")
                .callable
                .overridden_call_realizations,
            vec![
                first.overridden_call_realizations[0].clone(),
                enriched.overridden_call_realizations[0].clone(),
            ]
            .into_boxed_slice()
        );
        assert_eq!(
            cp.external_callable(identity)
                .expect("the enriched callable")
                .callable
                .semantic_role,
            enriched.semantic_role
        );
    }

    /// A member reached first through a partial view has no generic signature yet. Its declaration
    /// supplies one later, and the backend names a reified argument by that signature's formals.
    #[test]
    fn reinterning_a_physical_callable_takes_the_later_generic_signature() {
        let cp = Classpath::new(vec![]);
        let partial = LibraryCallable::library(
            type_name("review/Holder"),
            "name",
            vec![],
            Ty::String,
            Ty::String,
            "()Ljava/lang/String;",
        );
        let identity = cp.intern_external_callable(&partial, ExternalCallableKind::Member, None);

        let mut declared = partial.clone();
        let signature = crate::libraries::GenericSig {
            formals: vec![crate::types::TyParamName::new("T")],
            formal_bounds: vec![Vec::new()],
            receiver: None,
            params: Vec::new(),
            ret: Ty::String,
            return_policy: crate::libraries::GenericReturnPolicy::Exact,
        };
        declared.generic_sig = Some(crate::shared::Shared::from(signature.clone()));

        assert_eq!(
            cp.intern_external_callable(&declared, ExternalCallableKind::Member, None),
            identity
        );
        assert_eq!(
            cp.external_callable(identity)
                .expect("the enriched callable")
                .callable
                .generic_sig
                .as_deref(),
            Some(&signature)
        );
    }

    /// A partial view built from a descriptor's parameters declares none; the declaration that
    /// reaches the same identity later supplies its Kotlin parameters, which a generic `T` slot
    /// needs where it erases like a value-class one.
    #[test]
    fn reinterning_a_physical_callable_takes_the_later_declared_parameters() {
        let cp = Classpath::new(vec![]);
        let partial = LibraryCallable::library(
            type_name("review/Holder"),
            "put",
            vec![Ty::obj("java/lang/Object")],
            Ty::Unit,
            Ty::Unit,
            "(Ljava/lang/Object;)V",
        );
        assert_eq!(partial.declared_params, None);
        let identity = cp.intern_external_callable(&partial, ExternalCallableKind::Member, None);

        let mut declared = partial.clone();
        let parameter = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        declared.declared_params = Some(Box::new([parameter]));

        assert_eq!(
            cp.intern_external_callable(&declared, ExternalCallableKind::Member, None),
            identity
        );
        assert_eq!(
            cp.external_callable(identity)
                .expect("the enriched callable")
                .callable
                .declared_params
                .as_deref(),
            Some(&[parameter][..])
        );
    }

    #[test]
    fn declaration_owner_is_independent_of_the_physical_realization_kind() {
        let cp = Classpath::new(vec![]);
        let callable = LibraryCallable::library(
            type_name("fixture/physical/FacadeKt"),
            "operation",
            vec![],
            Ty::Unit,
            Ty::Unit,
            "()V",
        );
        let owner = SemanticCallableOwner::Package(type_name("fixture/semantic"));

        // A package property or mapped builtin can reuse a storage/member realization. The
        // declaration namespace remains semantic and must not be inferred from that physical kind.
        let identity = cp.intern_external_callable(
            &callable,
            ExternalCallableKind::StaticFieldRead,
            Some(owner),
        );

        assert_eq!(
            cp.external_callable(identity).unwrap().declaration_owner,
            Some(owner)
        );
    }
}

/// The parameters a compiled entry with `descriptor` takes after the `source` parameters the
/// declaration states. The entry is the one the provider aligned with that declaration, so its first
/// `source` parameters are the declaration's own, and what follows is the tail a compiler plugin
/// appended. Empty when the entry has none, or does not begin with the source parameters.
fn compiled_synthetic_parameters(descriptor: &str, source: usize) -> Box<[crate::types::Ty]> {
    // Only the tail is typed: nearly every entry ends with its source parameters.
    crate::jvm::names::parse_method_descriptor(descriptor)
        .map(|(entry, _)| {
            entry
                .into_iter()
                .skip(source)
                .map(crate::jvm::jvm_libraries::declared_desc_to_ty)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod compiled_synthetic_parameter_tests {
    use super::compiled_synthetic_parameters;
    use crate::types::Ty;

    #[test]
    fn the_parameters_after_the_source_ones_are_synthetic() {
        let tail = compiled_synthetic_parameters("(Ljava/lang/String;JII)V", 1);
        assert_eq!(&*tail, &[Ty::Long, Ty::Int, Ty::Int]);
    }

    #[test]
    fn a_member_without_source_parameters_takes_its_whole_entry_as_synthetic() {
        let tail = compiled_synthetic_parameters("(Landroidx/compose/runtime/Composer;I)V", 0);
        assert_eq!(tail.len(), 2);
        assert_eq!(tail[1], Ty::Int);
    }

    #[test]
    fn an_entry_with_fewer_parameters_than_the_source_ones_has_none() {
        assert!(compiled_synthetic_parameters("(J)V", 2).is_empty());
        assert!(compiled_synthetic_parameters("not a descriptor", 1).is_empty());
    }

    #[test]
    fn an_entry_of_only_the_source_parameters_has_none() {
        assert!(compiled_synthetic_parameters("(Ljava/lang/String;)V", 1).is_empty());
    }
}

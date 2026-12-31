//! A Kotlin builtin property that a JVM class declares through its zero-argument realizing method.
//!
//! `java.util.Collection.size()` realizes `Collection.size`, and `java.util.HashMap.keySet()`
//! overrides `Map.keys`, whose JVM realization is named `keySet`. kotlinc's Java scope shows each
//! such method as the builtin property it overrides, read through the property's getter
//! (`<get-keys>`), so the provider normalizes it into a [`PropertyInfo`] on the declaring class.
//! The Java result is enhanced from the builtin property's declared type, which also marks the
//! positions it fixes not-null ([`enhance_from_overridden`]).

use super::*;
use krusty_core::enhanced_nullability::enhance_from_overridden;

impl JvmLibraries {
    /// The builtin property `name` as `recv`'s class declares it through a realizing member.
    ///
    /// A builtin declaration is published under its source name and carries its JVM name
    /// (`Map.keys` realized by `keySet`), so it is among `functions`, the members named `name`. A
    /// Java method overriding it is published under its own JVM name (`HashMap.keySet()`), so for a
    /// property realized under another JVM name the members of that name are candidates too. Either
    /// way the realization is the zero-argument member with the mapping's JVM name and descriptor.
    pub(super) fn builtin_property_realization(
        &self,
        recv: Ty,
        name: &str,
        functions: &mut FunctionSet,
        mapped_property: Option<&MappedBuiltinMember>,
        function_renames: &[MappedBuiltinMember],
    ) -> Option<PropertyInfo> {
        let owner = recv.kotlin_class_internal()?;
        let renamed = mapped_property
            .filter(|mapping| mapping.physical_name != name)
            .map(|mapping| {
                self.member_functions_with_renames(recv, &mapping.physical_name, function_renames)
            });
        let declared = functions
            .overloads
            .iter()
            .chain(renamed.iter().flat_map(|renamed| &renamed.overloads))
            .find(|function| {
                function.callable.params.is_empty()
                    && mapped_property.is_none_or(|mapping| {
                        function.callable.physical_name() == mapping.physical_name
                            && function.callable.descriptor == mapping.descriptor
                    })
            })
            .cloned();
        let function = declared.or_else(|| {
            mapped_property.and_then(|mapping| self.inherited_realizing_method(owner, mapping))
        })?;
        let mut getter = function.callable.clone();
        // `FunctionInfo` keeps Kotlin declaration modality separately from its physical callable
        // handle. A builtin property synthesized from the corresponding zero-arg member must restore
        // that semantic fact: mapped `java.util.Collection.size()` is a usable JVM method handle,
        // while Kotlin `Collection.size` remains abstract and therefore cannot compete with a
        // concrete interface default in `super.size`.
        getter.is_abstract = function.flags.is_abstract;
        let ty = function
            .generic_sig
            .as_ref()
            .map(|signature| signature.ret)
            .unwrap_or_else(|| function.ret.apply(getter.ret));
        let (ty, marks) =
            match mapped_property.and_then(|mapping| self.overridden_property_type(mapping)) {
                Some(overridden) => enhance_from_overridden(ty, overridden),
                None => (ty, crate::libraries::TypeEnhancement::NONE),
            };
        getter.ret = ty;
        getter.enhanced_result.marks = marks;
        // The realizing method and the builtin property are one declaration, however the mapping
        // reached this classifier: the method is not also a source function, or interface
        // delegation would forward both.
        let (physical_name, descriptor) =
            (getter.physical_name().to_owned(), getter.descriptor.clone());
        let return_value_status = function.flags.return_value_status;
        let visibility = function.visibility;
        let overrides = self.overrides_superclass_function(owner, &physical_name, &descriptor);
        functions.overloads.retain(|candidate| {
            !candidate.callable.params.is_empty()
                || candidate.callable.physical_name() != physical_name
                || candidate.callable.descriptor != descriptor
                || (overrides && candidate.flags.realizes_kotlin_property)
        });
        Some(PropertyInfo {
            stores_backing_field: false,
            return_value_status,
            name: name.to_string(),
            kind: PropKind::Member,
            receiver: Some(recv),
            associated_classifier: None,
            associated_access_owner: None,
            companion_associated: false,
            formals: Vec::new(),
            ty,
            context_count: 0,
            context_param_names: Vec::new(),
            context_parameter_identities: Vec::new(),
            getter,
            setter: None,
            setter_visibility: visibility,
            setter_parameter_name: None,
            is_const: false,
            implicit_integer_coercion: false,
            compile_time_constant: None,
            metadata_constant_read: false,
            deprecated_hidden: false,
            accessor_availability: Default::default(),
            is_final: false,
            visibility,
            owner,
            receiver_rank: 0,
            source_key: None,
            stable_declaration: None,
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            producer: PropertyProducer::KotlinAccessor,
            read_stability: crate::libraries::PropertyReadStability::Unstable,
        })
    }

    /// The method a Java class inherits that realizes `mapping`, when the superclass declaring it
    /// is not itself below the builtin: `size()` of a plain class that a `java.util.Set` extends
    /// is that set's `size`. A superclass below the builtin publishes the property itself.
    fn inherited_realizing_method(
        &self,
        owner: TypeName,
        mapping: &MappedBuiltinMember,
    ) -> Option<FunctionInfo> {
        if self.cp.find_name(owner)?.meta.is_present() {
            return None;
        }
        let superclass = |class: &TypeName| self.cp.find_name(*class)?.super_class;
        let declaring = std::iter::successors(superclass(&owner), superclass).find(|class| {
            self.cp.find_name(*class).is_some_and(|info| {
                info.method(&mapping.physical_name, &mapping.descriptor)
                    .is_some()
            })
        })?;
        if self.is_classfile_subtype(declaring, mapping.physical_owner) {
            return None;
        }
        let record = self.classifier_record(declaring)?;
        let mut function = record
            .declared_callables
            .get(&mapping.physical_name)?
            .functions()
            .iter()
            .find(|function| {
                !function.flags.is_abstract
                    && function.callable.params.is_empty()
                    && function.callable.descriptor == mapping.descriptor
            })
            .cloned()?;
        // The superclass states the result over its own type parameters; `owner` supplies their
        // arguments.
        let view = self.superclass_application(owner, declaring)?;
        if let Some(signature) = function.generic_sig.as_mut() {
            signature.ret =
                crate::types::ty_subst(signature.ret, &applied_arguments(&record, view));
        }
        Some(function)
    }

    /// The application of `ancestor`, a superclass of the Java class `owner`, over `owner`'s own
    /// type parameters.
    fn superclass_application(&self, owner: TypeName, ancestor: TypeName) -> Option<Ty> {
        let class = self.cp.find_name(owner)?;
        let superclass = class.super_class?;
        let stated = self
            .java_class_signature(&class, self.java_nullness_scope(&class))
            .and_then(|(_, _, supertypes)| {
                supertypes
                    .into_iter()
                    .find(|supertype| supertype.obj_internal() == Some(superclass))
            });
        let mut view =
            self.java_raw_occurrences(stated.unwrap_or_else(|| Ty::obj_name(superclass)));
        let mut current = superclass;
        while current != ancestor {
            let record = self.classifier_record(current)?;
            let superclass = self.cp.find_name(current)?.super_class?;
            let template = record
                .supertype_templates
                .iter()
                .find(|supertype| supertype.obj_internal() == Some(superclass))?;
            view = crate::types::ty_subst(*template, &applied_arguments(&record, view));
            current = superclass;
        }
        Some(view)
    }

    /// Whether the classfile `class` is `ancestor` or names it among its transitive supertypes.
    fn is_classfile_subtype(&self, class: TypeName, ancestor: TypeName) -> bool {
        let mut pending = vec![class];
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some(current) = pending.pop() {
            if current == ancestor {
                return true;
            }
            if !seen.insert(current) {
                continue;
            }
            if let Some(info) = self.cp.find_name(current) {
                pending.extend(info.super_class);
                pending.extend(info.interfaces.iter());
            }
        }
        false
    }

    /// The declared type of the builtin property `mapping` realizes, as `.kotlin_builtins` states
    /// it (`MutableMap.entries: MutableSet<MutableMap.MutableEntry<K, V>>`).
    fn overridden_property_type(&self, mapping: &MappedBuiltinMember) -> Option<Ty> {
        self.cp
            .builtin_members_name(mapping.declaration_owner)
            .into_iter()
            .find(|member| {
                member.name == mapping.source_name
                    && member.params.is_empty()
                    && member.descriptor == mapping.descriptor
            })?
            .generic_sig
            .map(|signature| signature.ret)
    }
}

/// The classifier's type parameters bound to the arguments of its application `view`.
fn applied_arguments(record: &LibraryType, view: Ty) -> crate::types::TyParamBindings {
    record
        .type_params()
        .iter()
        .map(|formal| crate::types::TyParamName::from(formal.as_str()))
        .zip(view.type_args().iter().copied())
        .collect()
}

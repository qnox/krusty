//! Normalize dependency declarations into stable provider identities.
//!
//! Classifier, spelling-indexed, property, and cached-inline views can discover the same target
//! declaration in different orders. This boundary publishes one identity for the joined physical
//! realization and semantic declaration owner, plus its complete source parameter/visibility
//! facets, before checked FIR carries it to a backend.

use super::JvmLibraries;
use crate::libraries::{
    FnKind, FunctionInfo, LibraryCallable, LibraryMember, PropKind, PropertyInfo,
};
use crate::types::{SemanticCallableOwner, TypeName};

impl JvmLibraries {
    pub(super) fn register_external_constructor(
        &self,
        owner: TypeName,
        member: &mut LibraryMember,
    ) {
        let callable = LibraryCallable::constructor(owner, member);
        let declaration_owner = Some(SemanticCallableOwner::Classifier(owner));
        let identity = member
            .external_identity
            .filter(|identity| {
                self.cp
                    .external_callable(*identity)
                    .is_some_and(|realization| realization.declaration_owner == declaration_owner)
            })
            .inspect(|identity| {
                self.cp.enrich_external_callable(*identity, &callable);
            })
            .unwrap_or_else(|| {
                self.cp.intern_external_callable(
                    &callable,
                    super::super::classpath::ExternalCallableKind::Constructor,
                    declaration_owner,
                )
            });
        member.external_identity = Some(identity);
        member.declaration_owner = declaration_owner;
    }

    pub(super) fn register_external_callable(
        &self,
        callable: &mut LibraryCallable,
        kind: FnKind,
        declaration_owner: Option<SemanticCallableOwner>,
    ) {
        if !matches!(callable.origin, crate::libraries::Origin::Library) {
            return;
        }
        if callable.overridden_call_realizations.is_empty() {
            callable.overridden_call_realizations =
                self.function_call_realizations(&callable.name, callable);
        }
        if let Some(plan) = callable.inline_body_plan.as_deref_mut() {
            self.register_inline_body_plan_dependencies(plan);
        }
        // A declaration discovered through more than one provider view keeps the exact semantic
        // owner published by the view that actually declared it. In particular, a Java static
        // field can be reached through both its classifier and package lookup, but it remains a
        // classifier declaration; re-homing it as a package callable would make its field
        // descriptor look like a method descriptor to the backend.
        let declaration_owner = callable.declaration_owner.or(declaration_owner);
        // The mapped Java classifier's method behind a Kotlin builtin property (`length()` of
        // `java/lang/CharSequence`) is that property's declaration, not a second one: a class
        // below both has one member to implement.
        let declaration_owner = match (kind, declaration_owner) {
            (FnKind::Member, Some(SemanticCallableOwner::Classifier(classifier))) => {
                Some(SemanticCallableOwner::Classifier(
                    crate::jvm::mapped_builtin_declarations::property_realization_declaration(
                        classifier,
                        callable.physical_name(),
                        &callable.descriptor,
                    )
                    .unwrap_or(classifier),
                ))
            }
            (_, owner) => owner,
        };
        callable.declaration_owner = declaration_owner;
        if let Some(identity) = callable.external_identity {
            if self
                .cp
                .external_callable(identity)
                .is_some_and(|realization| realization.declaration_owner == declaration_owner)
            {
                self.cp.enrich_external_callable(identity, callable);
                return;
            }
            // A partial provider view can carry an identity interned before its exact semantic
            // owner was known. Re-home it under the complete declaration key instead of mutating
            // the meaning of an identity that checked FIR may already hold.
            callable.external_identity = None;
        }
        let kind = match kind {
            FnKind::TopLevel => super::super::classpath::ExternalCallableKind::TopLevel,
            FnKind::Extension => super::super::classpath::ExternalCallableKind::Extension,
            FnKind::Member => super::super::classpath::ExternalCallableKind::Member,
        };
        callable.external_identity = Some(self.cp.intern_external_callable(
            callable,
            kind,
            declaration_owner,
        ));
    }

    pub(super) fn register_external_inline_member(&self, member: &mut LibraryMember) {
        self.register_external_inline_callable(member, FnKind::Member);
    }

    /// Inline-plan caches are shared by immutable classpath composition, while callable identities
    /// are local to one `Classpath` instance. Always re-home a cached dependency through the
    /// consuming classpath's physical declaration key before the plan crosses the provider boundary.
    pub(super) fn register_external_inline_dependency_callable(
        &self,
        callable: &mut LibraryCallable,
        kind: FnKind,
    ) {
        let declaration_owner = callable.declaration_owner;
        callable.external_identity = None;
        self.register_external_callable(callable, kind, declaration_owner);
    }

    fn register_external_inline_callable(&self, member: &mut LibraryMember, kind: FnKind) {
        let Some(owner) = member.owner else {
            return;
        };
        let mut callable = FunctionInfo::classifier_member(kind, owner, member.clone()).callable;
        callable.external_identity = None;
        self.register_external_callable(
            &mut callable,
            kind,
            Some(SemanticCallableOwner::Classifier(owner)),
        );
        member.external_identity = callable.external_identity;
        member.declaration_owner = callable.declaration_owner;
    }

    /// Kotlin property metadata names the accessor's exact physical method, but its type-name
    /// annotation inventory lives on that method header. Publish it before interning the accessor
    /// so property-first and method-first discovery carry the same declaration evidence. A field
    /// or property annotation marker is never an accessor method. Keep semantic annotations
    /// the property provider has already projected onto this accessor.
    fn publish_accessor_method_annotations(&self, callable: &mut LibraryCallable) {
        if !matches!(callable.origin, crate::libraries::Origin::Library) {
            return;
        }
        let Some(class) = self.cp.find_name(callable.owner) else {
            return;
        };
        let Some(method) = class.method(callable.physical_name(), &callable.descriptor) else {
            return;
        };
        for &annotation in method.annotations.iter() {
            if !callable.annotations.contains(&annotation) {
                callable.annotations.edit(|values| values.push(annotation));
            }
        }
    }

    pub(super) fn register_external_property(
        &self,
        property: &mut PropertyInfo,
        declaration_owner: Option<SemanticCallableOwner>,
    ) {
        property.metadata_constant_read = self.java_field_is_metadata_constant_read(property);
        if property.producer == crate::libraries::PropertyProducer::KotlinAccessor {
            self.publish_accessor_method_annotations(&mut property.getter);
            if let Some(setter) = &mut property.setter {
                self.publish_accessor_method_annotations(setter);
            }
        }
        // A JavaBean projection reuses the Java methods' declarations; it does not declare Kotlin
        // accessors with generated property-parameter roles. The function provider publishes those
        // methods' exact parameter identities before this projection is registered.
        let declares_accessors = !property.accessor_derived();
        let kind = match property.kind {
            PropKind::TopLevel => FnKind::TopLevel,
            PropKind::Extension => FnKind::Extension,
            PropKind::Member | PropKind::MemberExtension => FnKind::Member,
        };
        property.getter.overridden_call_realizations =
            super::super::mapped_builtin_declarations::overridden_call_realizations_for_declaration(
                &property.name,
                &property.getter.descriptor,
                super::super::mapped_builtin_declarations::MappedBuiltinMemberKind::Property,
            )
            .into_boxed_slice();
        let getter_parameter_identities = property.physical_getter_parameter_identities();
        property.getter.visibility = property.visibility;
        self.register_external_callable(&mut property.getter, kind, declaration_owner);
        if declares_accessors {
            if let Some(identity) = property.getter.external_identity {
                self.cp.publish_external_callable_parameter_identities(
                    identity,
                    getter_parameter_identities,
                );
            }
        }
        let setter_parameter_identities = property.physical_setter_parameter_identities();
        if let Some(setter) = &mut property.setter {
            setter.visibility = property.setter_visibility;
            self.register_external_callable(setter, kind, declaration_owner);
            if declares_accessors {
                if let (Some(identity), Some(identities)) =
                    (setter.external_identity, setter_parameter_identities)
                {
                    self.cp
                        .publish_external_callable_parameter_identities(identity, identities);
                }
            }
        }
        let Some(getter) = property.getter.external_identity else {
            return;
        };
        let setter = property
            .setter
            .as_ref()
            .and_then(|setter| setter.external_identity);
        if property.companion_associated
            && matches!(declaration_owner, Some(SemanticCallableOwner::Package(_)))
        {
            self.cp
                .publish_external_callable_companion_extension(getter);
            if let Some(setter) = setter {
                self.cp
                    .publish_external_callable_companion_extension(setter);
            }
        }
        let identity = self.cp.intern_external_property(
            &property.name,
            getter,
            setter,
            declares_accessors,
            property.compile_time_constant.clone(),
        );
        property.getter.external_property_identity = Some(identity);
        if let Some(setter) = &mut property.setter {
            setter.external_property_identity = Some(identity);
        }
    }

    /// The applier scheme a Compose compiler recorded on the compiled declaration of `callable`.
    fn compiled_target_scheme(&self, callable: &LibraryCallable) -> Option<Box<str>> {
        let annotations = self.cp.method_annotations(
            callable.owner,
            callable.physical_name(),
            &callable.descriptor,
        )?;
        crate::libraries::applier_target::compiled_target_scheme(|class, argument| {
            annotations
                .iter()
                .filter(|applied| applied.annotation == class)
                .find_map(|applied| {
                    applied
                        .arguments
                        .iter()
                        .find_map(|(name, value)| match value {
                            crate::types::AnnotationValue::String(text) if name == argument => {
                                text.as_str().map(str::to_owned)
                            }
                            _ => None,
                        })
                })
        })
    }

    pub(super) fn register_external_callables(
        &self,
        callables: crate::libraries::Callables,
        declaration_owner: Option<SemanticCallableOwner>,
    ) -> crate::libraries::Callables {
        let (mut functions, mut properties) = callables.into_parts();
        for function in &mut functions.overloads {
            function.callable.visibility = function.visibility;
            function.callable.inline_modifiers = function
                .call_sig
                .inline_modifiers
                .clone()
                .into_boxed_slice();
            let parameter_identities = function.physical_parameter_identities();
            assert!(
                parameter_identities.is_some()
                    || function.visibility != crate::types::Visibility::Protected,
                "a normalized protected dependency function publishes every parameter identity"
            );
            // A classifier's member extension is realized as an instance method of the classifier,
            // the identity its member record already registered.
            let realization = match (function.kind, declaration_owner) {
                (FnKind::Extension, Some(SemanticCallableOwner::Classifier(_))) => FnKind::Member,
                (kind, _) => kind,
            };
            self.register_external_callable(&mut function.callable, realization, declaration_owner);
            if function.associated_classifier.is_some()
                && matches!(declaration_owner, Some(SemanticCallableOwner::Package(_)))
            {
                if let Some(identity) = function.callable.external_identity {
                    self.cp
                        .publish_external_callable_companion_extension(identity);
                }
            }
            if let Some(identity) = function.callable.external_identity {
                if function.call_sig.param_defaults.contains(&true) {
                    self.cp.publish_external_callable_parameter_defaults(
                        identity,
                        function.call_sig.param_defaults,
                    );
                }
            }
            if let Some(identity) = function.callable.external_identity {
                if function.call_sig.composable_params.contains(&true) {
                    self.cp.publish_external_callable_composable_parameters(
                        identity,
                        function.call_sig.composable_params,
                    );
                }
            }
            if let Some(identity) = function.callable.external_identity {
                if let Some(scheme) = self.compiled_target_scheme(&function.callable) {
                    self.cp
                        .publish_external_callable_target_scheme(identity, scheme);
                }
            }
            if let (Some(identity), Some(parameter_identities)) =
                (function.callable.external_identity, parameter_identities)
            {
                self.cp
                    .publish_external_callable_parameter_identities(identity, parameter_identities);
            }
        }
        for property in &mut properties.overloads {
            self.register_external_property(property, declaration_owner);
        }
        crate::libraries::Callables::from_parts(functions, properties)
    }

    /// A Java final field with no compile-time payload. Kotlin metadata still marks a `val`
    /// initialized from it `HAS_CONSTANT`. A Kotlin `@JvmField` lives on a class that has metadata
    /// and is not one of these, and a `const` or JLS constant already publishes its payload.
    fn java_field_is_metadata_constant_read(&self, property: &PropertyInfo) -> bool {
        if property.producer != crate::libraries::PropertyProducer::Field
            || property.setter.is_some()
            || property.is_const
            || property.compile_time_constant.is_some()
        {
            return false;
        }
        self.cp
            .find_name(property.owner)
            .is_some_and(|class| !class.meta.is_present())
    }
}

impl JvmLibraries {
    /// The inherited-call realizations of a function declared under the Kotlin name `name`
    /// (`CharSequence.get` realized as `charAt`, `MutableList.removeAt` as `remove`). kotlinc's
    /// Java class scope makes a Java method with the builtin's JVM name the builtin's override; a
    /// Java class that declares that method AND one with the Kotlin name (as `java.nio.CharBuffer`
    /// declares `charAt(int)` and `get(int)`) has a `get` of its own, which overrides no renamed
    /// builtin and keeps its own name at a call (JavaClassUseSiteMemberScope's CharBuffer case).
    /// Which methods the owner declares is read from its class file, which every query sees
    /// alike; an owner with no class file declares none.
    pub(super) fn function_call_realizations(
        &self,
        name: &str,
        callable: &LibraryCallable,
    ) -> Box<[crate::libraries::OverriddenCallRealization]> {
        let own_physical_name = callable.physical_name.as_deref().unwrap_or(&callable.name);
        let java_class = self
            .cp
            .find_name(callable.owner)
            .filter(|class| !class.meta.is_present());
        let declares_jvm_name = |physical_name: &str| {
            java_class.as_ref().is_some_and(|class| {
                class.methods.iter().any(|method| {
                    method.name == physical_name
                        && super::super::mapped_builtin_declarations::same_descriptor_parameters(
                            &method.descriptor,
                            &callable.descriptor,
                        )
                })
            })
        };
        super::super::mapped_builtin_declarations::overridden_call_realizations_for_declaration(
            name,
            &callable.descriptor,
            super::super::mapped_builtin_declarations::MappedBuiltinMemberKind::Function,
        )
        .into_iter()
        .filter(|realization| {
            realization.physical_name == *own_physical_name
                || !declares_jvm_name(&realization.physical_name)
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::fir::ResolvedParameterIdentity;
    use crate::libraries::{
        CallSig, Callables, FnKind, FunctionInfo, FunctionSet, LibraryCallable,
    };
    use crate::types::{type_name, SemanticCallableOwner, Ty, Visibility};

    #[test]
    fn register_external_callables_publishes_parameter_identities_for_public_functions() {
        let stdlib = crate::toolchain::stdlib_jar().expect("kotlin-stdlib jar is provisioned");
        let libs = super::JvmLibraries::new(std::sync::Arc::new(
            crate::jvm::classpath::Classpath::new(vec![stdlib]),
        ))
        .expect("initialize JVM libraries");
        let owner = type_name("dep/Base");
        let mut function = FunctionInfo::plain(
            FnKind::Member,
            Some(Ty::obj_name(owner)),
            LibraryCallable::library(
                owner,
                "configure",
                vec![Ty::String],
                Ty::String,
                Ty::String,
                "(Ljava/lang/String;)Ljava/lang/String;",
            ),
        );
        function.visibility = Visibility::Public;
        function.call_sig =
            CallSig::metadata_member(1, vec!["builder".to_string()], Vec::new(), None);

        let registered = libs.register_external_callables(
            Callables::Functions(FunctionSet {
                overloads: vec![function],
            }),
            Some(SemanticCallableOwner::Classifier(owner)),
        );
        let identity = registered.functions()[0]
            .callable
            .external_identity
            .expect("registered dependency function has external identity");
        let realization = libs
            .cp
            .external_callable(identity)
            .expect("classpath answers for registered identity");
        assert_eq!(
            &*realization.parameter_identities,
            &[ResolvedParameterIdentity::Source("builder".into())]
        );
    }
}

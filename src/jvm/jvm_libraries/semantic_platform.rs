//! The JVM's implementation of [`SemanticPlatform`].

use super::collection_canonicalization::canonicalize_jvm_collections;
use super::{override_slots, signature_formals, JvmLibraries};
use crate::jvm::{classpath, jvm_class_map};
use crate::libraries::{LibraryMember, PropertyInfo, SemanticPlatform};
use crate::types::{type_name, Ty, TyKind, TypeName};

/// The JVM platform's contribution to Kotlin's default imports. The language-level `kotlin.*` set is
/// composed with this list in the import-level builder and in the seed filter, so neither list is duplicated.
const PLATFORM_DEFAULT_IMPORT_PACKAGES: &[&str] = &["java.lang", "kotlin.jvm"];

impl SemanticPlatform for JvmLibraries {
    fn declaration_header(
        &self,
        classifier: TypeName,
    ) -> Option<crate::libraries::DeclarationHeader> {
        self.classpath_declaration_header(classifier)
    }

    fn declared_members(&self, classifier: TypeName) -> Option<crate::libraries::DeclaredMembers> {
        self.classpath_declared_members(classifier)
    }

    fn abi(&self) -> Option<&dyn crate::libraries::PlatformAbi> {
        Some(self)
    }

    fn platform_class(&self, classifier: TypeName) -> Option<TypeName> {
        jvm_class_map::java_class(classifier)
    }

    fn mapped_classifier(&self, class: TypeName) -> Option<TypeName> {
        jvm_class_map::kotlin_class(class)
    }

    fn dependency_access_policy(&self) -> &dyn crate::libraries::DependencyAccessPolicy {
        self
    }

    fn member_read_stability(
        &self,
        file: u32,
        property: &PropertyInfo,
    ) -> crate::libraries::PropertyReadStability {
        let stability = self.scoped_property_stability.borrow();
        if stability.is_empty() {
            return property.read_stability;
        }
        let accessor = (
            property.owner,
            property.getter.name.clone(),
            property.getter.descriptor.clone(),
        );
        let Some(stability) = stability.get(&accessor) else {
            return property.read_stability;
        };
        if self
            .cp
            .grants_internal_access_in(Some(file), property.owner)
        {
            stability.within_module
        } else {
            stability.across_modules
        }
    }

    fn validate_initialization(&self) -> Result<(), crate::libraries::PlatformInitializationError> {
        self.cp.validate_lazy_class_loads()
    }

    /// The token the reference compiler writes for this target, as in
    /// `the 'expect' declaration 'foo' has no 'actual' declaration in module '<m> for JVM'.`
    fn diagnostic_target_name(&self) -> Option<&str> {
        Some("JVM")
    }

    /// kotlinc's JVM `FirArrayOfNullableNothingExpressionChecker`: a JVM array needs a runtime
    /// element class, and `Nothing?` has none.
    fn array_of_nullable_nothing_error(&self) -> Option<&'static str> {
        Some("'Array<Nothing?>' is not supported on the JVM.")
    }

    /// kotlinc's JVM `FirJvmSuspensionPointInsideMutexLockChecker`.
    fn rejects_suspension_in_critical_sections(&self) -> bool {
        true
    }

    fn has_pending_source_constants(&self) -> bool {
        !self.source_headers.borrow().links.is_empty()
    }

    fn advance_source_constants(
        &self,
        files: &[crate::libraries::SourceConstantFile<'_>],
        classes: &[crate::libraries::SourceConstantClass<'_>],
    ) -> bool {
        self.resolve_java_source_constants(files, classes)
    }

    fn install_source_module_headers(
        &self,
        sources: &[crate::libraries::PlatformSourceHeaderInput<'_>],
        source_classifiers: &[(TypeName, crate::types::Visibility)],
    ) -> Result<(), crate::libraries::SourceHeaderError> {
        self.install_java_source_headers(sources, source_classifiers)
    }

    fn is_optional_expectation(&self, classifier: TypeName) -> bool {
        if !self.optional_annotations.contains(classifier) {
            return false;
        }

        // Ranked below class files (kotlinc): a target declaration shadows the optional header.
        !self.cp.class_exists_name(classifier)
            && self.cp.type_alias_target_name(classifier).is_none()
            && self.cp.builtin_classifier_name(classifier).is_none()
    }

    fn inherits_classifier_callables(&self, internal: TypeName) -> bool {
        // A mapped Kotlin classifier is a Kotlin declaration realized by a JDK class: it has no
        // Java statics to inherit. A Java interface's statics stay on the interface: `Facet.marker()`
        // is never `Impl.marker()` or an unqualified `marker()` inside an implementor.
        self.cp.find_name(internal).is_some_and(|classifier| {
            !classifier.meta.is_present()
                && classifier.this_class == internal
                && !classifier.is_interface()
        })
    }

    fn function_type(&self, arity: usize) -> Option<Ty> {
        Some(crate::libraries::function_classifiers::function_type(arity))
    }

    fn is_erased_contract_callable(&self, callable: &crate::libraries::LibraryCallable) -> bool {
        // The physical declaration owner is a JVM-library fact: a classpath callable is owned by
        // its file facade. Target-neutral code sees only the declaring package.
        crate::contracts::is_contract_intrinsic(callable, self.top_level_callable_package(callable))
    }

    fn top_level_callable_package(&self, callable: &crate::libraries::LibraryCallable) -> TypeName {
        // A classpath callable's owner is its file facade class; a compiler-declared one names
        // its package directly.
        if self.cp.find_name(callable.owner).is_some() {
            callable.owner.namespace()
        } else {
            callable.owner
        }
    }

    fn contract_dsl_member(
        &self,
        callable: &crate::contracts::SelectedDslCallable<'_>,
    ) -> Option<crate::contracts::DslMember> {
        crate::contracts::dsl_member(callable)
    }

    fn implicit_common_supertypes(&self, types: &[Ty]) -> Vec<crate::libraries::SemanticSupertype> {
        let boxed_builtin = |ty: Ty| {
            let ty = ty.non_null();
            ty.jvm_boxed_ref().is_some() || ty == Ty::String
        };
        if types.len() > 1 && types.iter().copied().all(boxed_builtin) {
            vec![
                crate::libraries::SemanticSupertype {
                    name: type_name("kotlin/Comparable"),
                    type_parameters: 1,
                },
                crate::libraries::SemanticSupertype {
                    name: type_name("java/io/Serializable"),
                    type_parameters: 0,
                },
            ]
        } else {
            Vec::new()
        }
    }

    fn top_level_associated_property(&self, package: TypeName, name: &str) -> Option<PropertyInfo> {
        let property =
            self.associated_property_for_static_field(self.top_level_static_field(package, name)?)?;
        (!property.deprecated_hidden).then_some(property)
    }

    fn external_property_diagnostic_label(
        &self,
        property: crate::fir::ExternalPropertyId,
        name: &str,
        ty: Ty,
    ) -> Option<String> {
        let property = self.cp.external_property(property)?;
        let realization = self.cp.external_callable(property.getter)?;
        let declaration = match realization.kind {
            classpath::ExternalCallableKind::InstanceFieldRead
            | classpath::ExternalCallableKind::InstanceFieldWrite => "field",
            classpath::ExternalCallableKind::StaticFieldRead
            | classpath::ExternalCallableKind::StaticFieldWrite => "static field",
            classpath::ExternalCallableKind::TopLevel
            | classpath::ExternalCallableKind::Extension
            | classpath::ExternalCallableKind::Member
            | classpath::ExternalCallableKind::Constructor => return None,
        };
        Some(format!("{declaration} {name}: {}", ty.source_name()))
    }

    fn value_underlying(&self, ty: Ty) -> Option<Ty> {
        match ty {
            u if u.is_unsigned() => u.scalar_value_repr(),
            _ => self
                .classifier_record(ty.obj_internal()?)
                .and_then(|t| t.value_underlying),
        }
    }

    fn library_value_form(&self, ty: Ty) -> Ty {
        // A reference type erases to its JVM internal name (a Kotlin collection → its single
        // `java/util/*` interface) with type arguments dropped — exactly what a descriptor-read
        // constructor/method parameter carries. Arrays recurse into their element (`Array<Set<String>>`
        // → `[Ljava/util/Set;` on the descriptor side), so a nested collection element normalizes too.
        // Other kinds (primitives, `String`, function types) already compare exactly across the sides.
        match ty.kind() {
            // Kotlin scalar classifiers are semantic class identities in core. At this JVM boundary their
            // non-null value form is the scalar carrier (`kotlin/Int` -> `I`, `UInt` -> `I`), never the
            // wrapper class used by a nullable/generic position.
            _ if ty.scalar_value_repr().is_some() => ty.scalar_value_repr().unwrap(),
            // A boxed `Array<T>` keeps its kind and recurses into the element (erasing the element's own
            // generic args), so `Array<Set<String>>` → `Array<Set>` (`[Ljava/util/Set;`). Mapping it
            // through the generic `Obj` arm would drop the element entirely and collapse a reference
            // `Array<Int>` (`[Ljava/lang/Integer;`) to a primitive `IntArray` (`[I`).
            _ if ty.is_reference_array() => {
                let e = ty.array_elem().unwrap_or_else(|| Ty::obj("kotlin/Any"));
                Ty::obj_args("kotlin/Array", &[self.library_value_form(e)])
            }
            TyKind::Obj(internal, _) => Ty::obj_name(jvm_class_map::to_jvm_type_name(internal)),
            _ => ty,
        }
    }

    fn library_value_form_name(&self, internal: TypeName) -> TypeName {
        jvm_class_map::to_jvm_type_name(internal)
    }

    fn provider_override_result_refines(
        &self,
        source: &dyn crate::symbol_source::SymbolSource,
        implementation: Ty,
        declaration: Ty,
    ) -> bool {
        override_slots::result_refines(self, source, implementation, declaration)
    }

    fn type_alias_expansion(&self, internal: TypeName) -> Option<crate::libraries::AliasExpansion> {
        self.cp.type_alias_expansion(internal).and_then(|alias| {
            let target = Self::normalized_type_alias_target(alias.target, alias.expansion)?;
            Some(crate::libraries::AliasExpansion {
                identity: internal,
                declaration_name: alias.declaration_name,
                target: self.canonical_source_type_name(target),
                formals: alias.formals,
                expansion_spelling: alias.expansion_spelling,
                // Metadata may name a mapped JVM collection as the expanded classifier. Normalize
                // the complete template at the provider boundary so core resolution only sees
                // source identities, including inside projections, function types, and nullability.
                expansion: canonicalize_jvm_collections(alias.expansion),
            })
        })
    }

    fn canonical_source_type_name(&self, internal: TypeName) -> TypeName {
        // The frontend always reasons in the canonical Kotlin declaration space. A classpath lookup
        // may find the JVM realization (`java/lang/String`, `java/util/List`), but its source identity
        // is the one `.kotlin_builtins` record that declares the Kotlin API. Keeping the physical name
        // here loses members such as inherited `CharSequence.length` and creates a second class model.
        // Only a group Java source maps to Kotlin has that identity: `java.lang.Void` is the realization
        // `Nothing` erases to, yet a Java or Kotlin reference to it names the ordinary Java class.
        // A collection face that physically owns the realizing method (`java.util.Map.size`,
        // `java.util.Collection.size`) keeps that Java classifier. The erasure table does not name
        // those two classes: the realization records do.
        if Self::java_face_keeps_own_realizing_methods(internal) {
            return internal;
        }
        jvm_class_map::to_kotlin_source_type_name(internal)
    }

    fn mapped_kotlin_class(&self, internal: TypeName) -> Option<TypeName> {
        jvm_class_map::is_explicit_jvm_spelling(internal)
            .then(|| jvm_class_map::to_kotlin_type_name(internal))
    }

    fn is_default_library_owner(&self, internal: TypeName) -> bool {
        // One identity table owns every Kotlin builtin and its mapped JVM face. This capability used
        // to be inferred from three partial maps (Kotlin spelling, collection inverse, and a curated
        // interface-name subset), so adding a mapped class could change the answer depending on which
        // unrelated facet happened to list it.
        internal.starts_with("kotlin/")
            || jvm_class_map::type_name_to_jvm_builtin_internal(internal).is_some()
    }

    fn boxed_primitive(&self, ty: Ty) -> Option<Ty> {
        let internal = ty.non_null().obj_internal()?;
        jvm_class_map::wrapper_to_kotlin_prim_name(internal).map(classpath::kotlin_name_to_ty)
    }

    fn property_reference_type(&self, arity: usize, mutable: bool, args: &[Ty]) -> Option<Ty> {
        crate::libraries::function_classifiers::property_reference_type(arity, mutable, args)
    }

    fn function_reference_type(&self, function: Ty) -> Option<Ty> {
        crate::libraries::function_classifiers::function_reference_type(function)
    }

    fn class_literal_type(&self) -> Option<Ty> {
        // A Kotlin class-literal expression `X::class` has type `kotlin.reflect.KClass` (emitted via
        // `Reflection.getOrCreateKotlinClass`); `X::class.java` unwraps it back to `java.lang.Class`.
        Some(Ty::obj("kotlin/reflect/KClass"))
    }

    fn intrinsic_property(&self, receiver: Ty, name: &str) -> Option<LibraryMember> {
        if name != "javaClass" || !receiver.non_null().is_reference() {
            return None;
        }
        let mut member = LibraryMember::new(
            "getClass".to_string(),
            vec![],
            Ty::obj("java/lang/Class"),
            "()Ljava/lang/Class;".to_string(),
        );
        member.owner = Some(type_name("java/lang/Object"));
        Some(member)
    }

    fn platform_default_import_packages(&self) -> &'static [&'static str] {
        PLATFORM_DEFAULT_IMPORT_PACKAGES
    }

    fn inherited_accessor_properties(
        &self,
        source: &dyn crate::symbol_source::SymbolSource,
        receiver: Ty,
        property: &str,
    ) -> crate::libraries::PropertySet {
        self.inherited_accessor_properties_for(source, receiver, property)
    }

    fn kotlin_receiver_synthetic_setter(
        &self,
        source: &dyn crate::symbol_source::SymbolSource,
        receiver: Ty,
        property: &PropertyInfo,
    ) -> Option<PropertyInfo> {
        self.kotlin_receiver_synthetic_setter(source, receiver, property)
    }

    fn builtin_type_internal(&self, simple_name: &str) -> Option<String> {
        // Collection built-ins keep their `kotlin/collections/…` identity (read-only vs mutable);
        // normalize any JVM spelling the mapping returns back to the Kotlin identity so the core IR
        // stays in Kotlin names (the emitter re-maps at its boundary).
        let internal = jvm_class_map::kotlin_builtin_to_internal(simple_name)?;
        Some(jvm_class_map::to_kotlin_internal(internal).to_string())
    }

    fn signature_formal_names(&self, signature: &str) -> Vec<String> {
        signature_formals(signature)
    }
}

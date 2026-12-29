//! The mapped builtin members a JVM class's hierarchy realizes: the Kotlin declarations that its
//! mapped JVM supertypes (`java.util.List`, `java.lang.CharSequence`, `java.lang.Number`) stand
//! for, with the JVM names they keep.

use super::JvmLibraries;
use crate::jvm::mapped_builtin_declarations::MappedBuiltinMember;
use crate::types::TypeName;

impl JvmLibraries {
    /// Metadata declarations realized by the mapped collection interfaces in a concrete JVM class's
    /// hierarchy. The provider walks the physical hierarchy only to discover applied interfaces; the
    /// member set and Kotlin inheritance come from `.kotlin_builtins`.
    pub(super) fn mapped_collection_members(&self, internal: TypeName) -> Vec<MappedBuiltinMember> {
        let mut mappings = Vec::new();
        let mut seen = crate::fx_hash::HashSet::default();
        let root = crate::jvm::jvm_class_map::to_jvm_type_name(internal);
        let mut pending = std::collections::VecDeque::new();
        pending.push_back(root);
        while let Some(owner) = pending.pop_front() {
            if !seen.insert(owner) {
                continue;
            }
            // A collection face renames through its mutable declaration (`MutableList.removeAt`);
            // every other mapped JVM owner through the builtin it realizes (`CharSequence.get`
            // as `charAt`, `Number.toInt` as `intValue`) for the Java classes below it. The
            // mapped class's own members are not renamed: `java.lang.Number` named as a Java
            // class keeps `intValue`.
            if let Some(kotlin) =
                crate::jvm::jvm_class_map::jvm_collection_to_kotlin_mutable_type_name(owner)
                    .or_else(|| {
                        (owner != root)
                            .then(|| {
                                crate::jvm::jvm_class_map::jvm_to_kotlin_builtin_metadata_name(
                                    owner,
                                )
                            })
                            .flatten()
                    })
            {
                for mapping in self.cp.mapped_builtin_members_name(kotlin) {
                    if mapping.physical_owner != owner {
                        continue;
                    }
                    // The Java classifier being built keeps the methods that realize its own
                    // Kotlin properties. `java.util.Collection.size()` and `java.util.Map.size()`
                    // / `values()` / `keySet()` / `entrySet()` stay methods; `keys` and `entries`
                    // are not members of that Java type. The Kotlin face and every other class
                    // (`List`, `Set`, `HashMap`, `ArrayList`) still publish the properties: this
                    // classifier is then not the physical owner of the realizing method.
                    if mapping.is_property() && internal == owner {
                        continue;
                    }
                    if !mappings.contains(&mapping) {
                        mappings.push(mapping);
                    }
                }
            }
            if let Some(class) = self.cp.find_name(owner) {
                pending.extend(class.interfaces.iter_ids().chain(class.super_class));
            }
        }
        mappings
    }

    /// Whether this mapped collection face is the physical owner of a Kotlin property's realizing
    /// method. `java.util.Map` and `java.util.Collection` are, so a source spelling of those types
    /// stays the Java classifier and keeps the methods. `java.util.List` and `java.util.Set`
    /// declare `size()` in the JDK as well, but that method's physical owner is
    /// `java.util.Collection`, so their source spelling stays the Kotlin property.
    pub(super) fn java_face_keeps_own_realizing_methods(internal: TypeName) -> bool {
        crate::jvm::jvm_class_map::is_mapped_collection_face(internal)
            && crate::jvm::mapped_builtin_declarations::owns_property_realization(internal)
    }

    /// Kotlin property names whose realizing method this Java collection face owns
    /// (`physical_owner == internal`). A use of that Java type does not inherit those Kotlin
    /// properties. `List` and `Set` declare `size()` themselves, but the owner of that realizing
    /// method is `Collection`, so the names are not hidden there.
    pub(super) fn java_face_hidden_kotlin_properties(&self, internal: TypeName) -> Vec<String> {
        if !crate::jvm::jvm_class_map::is_mapped_collection_face(internal) {
            return Vec::new();
        }
        let Some(kotlin) =
            crate::jvm::jvm_class_map::jvm_collection_to_kotlin_mutable_type_name(internal)
        else {
            return Vec::new();
        };
        self.cp
            .mapped_builtin_members_name(kotlin)
            .into_iter()
            .filter(|mapping| mapping.is_property() && mapping.physical_owner == internal)
            .map(|mapping| mapping.source_name)
            .collect()
    }

    /// Whether `internal`'s zero-argument property realization `physical_name` also overrides a
    /// method that a superclass publishes as an ordinary function (`Hashtable.size()` over
    /// `Dictionary.size()`). The method then stays a function too, flagged as the property's
    /// realization, so that it implements and hides the superclass function.
    pub(super) fn overrides_superclass_function(
        &self,
        internal: TypeName,
        physical_name: &str,
        descriptor: &str,
    ) -> bool {
        let superclass = |class: &TypeName| self.cp.find_name(*class)?.super_class;
        std::iter::successors(superclass(&internal), superclass)
            .find(|class| {
                self.cp
                    .find_name(*class)
                    .is_some_and(|info| info.method(physical_name, descriptor).is_some())
            })
            .and_then(|owner| self.classifier_record(owner))
            .is_some_and(|owner| {
                owner
                    .declared_callables
                    .get(physical_name)
                    .is_some_and(|callables| !callables.functions().is_empty())
            })
    }

    /// A mapped builtin property and its JVM getter are one property declaration, not a second
    /// source function. Its exact realization stays, but the accessor is not published again in the
    /// function namespace (or interface delegation would forward both), unless it also overrides a
    /// superclass function.
    pub(super) fn drop_mapped_property_accessor(
        &self,
        internal: TypeName,
        mapping: &MappedBuiltinMember,
        functions: &mut crate::libraries::FunctionSet,
    ) {
        let overrides = self.overrides_superclass_function(
            internal,
            &mapping.physical_name,
            &mapping.descriptor,
        );
        functions.overloads.retain(|function| {
            function.callable.physical_name() != mapping.physical_name
                || function.callable.descriptor != mapping.descriptor
                || (overrides && function.flags.realizes_kotlin_property)
        });
    }

    /// Record that a member function realizes the Kotlin property of `source_name`. The link is
    /// this provider's mapped member: the same physical method, including on a Java face that
    /// keeps the method instead of publishing the property. Common candidate selection reads
    /// [`crate::libraries::FnFlags::realizes_kotlin_property`] and does not compare a platform
    /// signature to rediscover it.
    pub(super) fn record_kotlin_property_realizations(
        &self,
        internal: TypeName,
        source_name: &str,
        functions: &mut crate::libraries::FunctionSet,
    ) {
        let mappings = self.kotlin_property_realizations(internal, source_name);
        if mappings.is_empty() {
            return;
        }
        for function in &mut functions.overloads {
            if function.kind != crate::libraries::FnKind::Member {
                continue;
            }
            let physical_name = function.callable.physical_name();
            let descriptor = function.callable.descriptor.as_str();
            if mappings.iter().any(|mapping| {
                mapping.physical_name == physical_name && mapping.descriptor == descriptor
            }) {
                function.flags.realizes_kotlin_property = true;
            }
        }
    }

    /// Property mappings of `source_name` this classifier realizes. A Java face does not publish
    /// the property (`mapped_collection_members` skips it), but its method is still that property's
    /// realizing method, so the mapping is included here.
    fn kotlin_property_realizations(
        &self,
        internal: TypeName,
        source_name: &str,
    ) -> Vec<MappedBuiltinMember> {
        let mut mappings = self.mapped_collection_members(internal);
        mappings.retain(|mapping| mapping.is_property() && mapping.source_name == source_name);
        if !crate::jvm::jvm_class_map::is_mapped_collection_face(internal) {
            return mappings;
        }
        let Some(kotlin) =
            crate::jvm::jvm_class_map::jvm_collection_to_kotlin_mutable_type_name(internal)
        else {
            return mappings;
        };
        let mut declaring_face = self
            .cp
            .mapped_builtin_members_name(kotlin)
            .into_iter()
            .filter(|mapping| {
                mapping.is_property()
                    && mapping.physical_owner == internal
                    && mapping.source_name == source_name
                    && !mappings.contains(mapping)
            })
            .collect::<Vec<_>>();
        mappings.append(&mut declaring_face);
        mappings
    }

    /// Kotlin source renames for function members only. Property mappings are consumed separately
    /// by `declared_callables_for`, where they become `PropertyInfo` declarations backed by the
    /// concrete class's physical zero-argument method.
    pub(super) fn mapped_collection_function_renames(
        &self,
        internal: TypeName,
    ) -> Vec<MappedBuiltinMember> {
        self.mapped_collection_members(internal)
            .into_iter()
            .filter(|mapping| {
                !mapping.is_property() && mapping.source_name != mapping.physical_name
            })
            .collect()
    }
}

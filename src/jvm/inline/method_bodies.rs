//! JVM realization facts consumed while emitting an already-checked call or property access.
//!
//! This is the narrow provider boundary between the emitter and classpath-backed bytecode. It
//! exposes physical owners, descriptors, fields, and method bodies only after frontend resolution
//! has selected the semantic declaration; none of these facts participate in source resolution.

use crate::jvm::classreader::MethodCode;
use crate::types::TypeName;

/// A platform realization selected only while emitting an already-resolved semantic member call.
/// Nothing in checking or common lowering sees this owner/descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticMemberRealization {
    pub owner: String,
    pub name: String,
    pub descriptor: String,
}

/// How a compiled class realizes a property read or write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropertyAccess {
    /// `getfield` / `getstatic <owner>.<name>:<descriptor>`.
    Field {
        owner: TypeName,
        name: String,
        descriptor: String,
        is_static: bool,
    },
    /// `invokevirtual` / `invokeinterface` / `invokestatic` / `invokespecial <owner>.<name><descriptor>`.
    Accessor {
        owner: TypeName,
        name: String,
        descriptor: String,
        is_static: bool,
        is_interface: bool,
        /// The physical receiver consumed as the leading parameter of a static accessor. This is
        /// present for a value-class member's static realization and absent for an ordinary JVM
        /// static. Instance accessors consume `owner` directly and leave this absent.
        static_receiver: Option<crate::types::Ty>,
        /// The accessor is a private method. Its own class calls it non-virtually
        /// (`invokespecial`), as kotlinc does; any other class reaches it through a bridge.
        is_private: bool,
    },
    /// `invokestatic <owner>.<name>…` — a synthetic static access bridge. An instance member's
    /// bridge takes the receiver as its first argument; a named object's static field does not.
    AccessBridge {
        owner: TypeName,
        name: String,
        descriptor: String,
        takes_receiver: bool,
        /// Source property named in the inline `lateinit` guard when this bridge performs a raw
        /// backing-field read. A bridge that dispatches to a getter leaves the guard in that body.
        inline_uninitialized_guard: Option<String>,
    },
}

/// How a class an inlined body constructs or loads is declared, for the classes the call site
/// regenerates (kotlinc's `isAnonymousClass || isSamWrapper`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegeneratedClass {
    /// An anonymous object or lambda class: its `InnerClasses` self entry has no simple name.
    AnonymousObject,
    /// A synthetic SAM-conversion wrapper class.
    SamWrapper,
}

/// The bytecode and physical-realization capabilities needed by JVM emission.
///
/// Whether a declaration is inline and which source declaration was selected are checked facts
/// carried in FIR/IR. Implementations answer only how that declaration is represented on the JVM.
pub trait MethodBodies {
    /// The compiled `Code` body of `owner.name descriptor`, or `None` if absent/abstract/native.
    fn body(&self, owner: &str, name: &str, descriptor: &str) -> Option<MethodCode>;

    /// The class file of `internal`, for a class an inlined body's objects are copied from.
    fn class_file(&self, _internal: &str) -> Option<Vec<u8>> {
        None
    }

    /// How the class file of `internal` declares it, when the call site regenerates it; `None` for
    /// any other class, and for one whose class file is not available.
    fn regenerated_class(&self, _internal: &str) -> Option<RegeneratedClass> {
        None
    }

    /// Whether `internal` is a class the call site does not regenerate only because its spelling
    /// is that of a SAM wrapper, although its class file declares a lambda or an object. kotlinc
    /// decides by spelling, so a `needClassReification` marker that leads to such a class stays
    /// unanswered and its reified operations unspecialized.
    fn is_spelled_as_sam_wrapper(&self, _internal: &str) -> bool {
        false
    }

    /// Whether the already-resolved `owner` is represented by a JVM interface, which determines
    /// the constant-pool reference kind.
    fn owner_is_interface_name(&self, _owner: TypeName) -> bool {
        false
    }

    /// Whether the compatibility-mode Kotlin interface `republisher` keeps its own receiver-first
    /// holder static named `name` for a default it inherits, though its class file declares no such
    /// method. `inherited_holder_descriptor` is the descriptor of the holder static the declaring
    /// interface's default is realized by. kotlinc forwards a class's inherited default to the
    /// holder of the direct superinterface the class names when that interface keeps one.
    fn republishes_inherited_holder(
        &self,
        _republisher: TypeName,
        _name: &str,
        _inherited_holder_descriptor: &str,
    ) -> bool {
        false
    }

    /// Whether an instruction-level method or field reference is private to its defining class.
    fn member_is_private(&self, _owner: &str, _name: &str, _descriptor: &str) -> bool {
        false
    }

    /// Whether an instruction-level method or field reference is declared with package or
    /// protected access: neither public nor private. Such a member is reachable from a destination
    /// class only when it is in the owner's package (or a subclass).
    fn member_is_package_scoped(&self, _owner: &str, _name: &str, _descriptor: &str) -> bool {
        false
    }

    /// Whether a bootstrap dependency is provably reachable from any destination class.
    ///
    /// This is intentionally stronger than “not private”: unknown, protected, package-private, or
    /// public members on non-public owners all return false. Bootstrap dependencies receive no
    /// verifier access check before linkage, so uncertainty must decline the splice.
    fn member_is_publicly_reachable(&self, _owner: &str, _name: &str, _descriptor: &str) -> bool {
        false
    }

    /// Whether a class named by a relocated bootstrap dependency is provably reachable from any
    /// destination class. Unknown and non-public classes return false.
    fn class_is_publicly_reachable(&self, _class: &str) -> bool {
        false
    }

    /// Whether a selected JVM method realization is static.
    fn method_is_static(&self, _owner: &str, _name: &str, _descriptor: &str) -> bool {
        false
    }

    /// The outer class whose static proxy realizes the companion method `owner.name descriptor`
    /// when that method is protected: the companion's own method is not callable from a subclass
    /// of the outer class in another package, so kotlinc calls the outer class's static proxy of a
    /// protected `@JvmStatic` member instead. `None` for any other method.
    fn companion_static_proxy(
        &self,
        _owner: TypeName,
        _name: &str,
        _descriptor: &str,
    ) -> Option<TypeName> {
        None
    }

    /// Decode a selected property read into its exact accessor or field realization.
    fn property_read_access(&self, _owner: TypeName, _property: &str) -> Option<PropertyAccess> {
        None
    }

    /// Decode a selected mutable-property write into its exact realization.
    fn property_write_access(&self, _owner: TypeName, _property: &str) -> Option<PropertyAccess> {
        None
    }

    /// Decode one checked external accessor identity into its exact JVM realization.
    fn external_property_access(
        &self,
        _accessor: crate::fir::ExternalCallableId,
    ) -> Option<PropertyAccess> {
        None
    }

    /// JVM storage for an already-resolved semantic singleton classifier.
    fn singleton_storage(&self, _classifier: TypeName) -> Option<(TypeName, String)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::MethodBodies;
    use crate::jvm::classreader::MethodCode;
    use crate::types::{type_name, TypeName};

    struct IdentityProbe {
        owner: RefCell<Option<TypeName>>,
    }

    impl MethodBodies for IdentityProbe {
        fn body(&self, _owner: &str, _name: &str, _descriptor: &str) -> Option<MethodCode> {
            None
        }

        fn owner_is_interface_name(&self, owner: TypeName) -> bool {
            self.owner.replace(Some(owner));
            owner == type_name("sample/Interface")
        }
    }

    #[test]
    fn interface_probe_preserves_the_resolved_owner_identity() {
        let probe = IdentityProbe {
            owner: RefCell::new(None),
        };
        let interface = type_name("sample/Interface");
        assert!(probe.owner_is_interface_name(interface));
        assert_eq!(probe.owner.take(), Some(interface));
    }
}

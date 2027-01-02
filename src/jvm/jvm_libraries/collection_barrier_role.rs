//! The collection ABI role of a classpath member, read at the provider boundary.

use super::JvmLibraries;
use crate::jvm::classpath::Classpath;
use crate::jvm::mapped_builtin_declarations::{
    names_a_collection_bridge, CollectionBridgeFailure as Failure, MappedBuiltinMemberKind,
};
use crate::types::TypeName;

impl JvmLibraries {
    /// JVM collection ABI role of one classpath member function. This normalization is
    /// deliberately at the provider boundary: consumers carry the typed role attached to the
    /// selected declaration and never compare a call, override, bridge, or emitted method spelling.
    ///
    /// A builtin declaration has the role itself. A class member (`AbstractList.contains`,
    /// `TreeMap.get`) has that of the builtin declaration it overrides.
    pub(super) fn collection_barrier_role(
        &self,
        owner: TypeName,
        builtin_owner: TypeName,
        source_name: &str,
        descriptor: &str,
    ) -> Option<crate::libraries::CollectionBarrier> {
        if !names_a_collection_bridge(source_name) {
            return None;
        }
        declared_collection_barrier_role(&self.cp, builtin_owner, source_name, descriptor).or_else(
            || {
                let (declaration, declared) =
                    self.overridden_type_safe_declaration(owner, source_name, descriptor)?;
                let role = declared_collection_barrier_role(
                    &self.cp,
                    declaration,
                    source_name,
                    &declared,
                )?;
                Some(crate::libraries::CollectionBarrier {
                    inherited: true,
                    ..role
                })
            },
        )
    }
}

/// The role of one exact decoded Kotlin builtin declaration.
pub(super) fn declared_collection_barrier_role(
    classpath: &Classpath,
    owner: TypeName,
    source_name: &str,
    descriptor: &str,
) -> Option<crate::libraries::CollectionBarrier> {
    use crate::libraries::CollectionBarrierOutcome as Outcome;
    let policy = classpath.collection_bridge_policy_name(
        owner,
        source_name,
        descriptor,
        MappedBuiltinMemberKind::Function,
    )?;
    let outcome = match policy.failure {
        Failure::False => Outcome::False,
        Failure::Null => Outcome::Null,
        Failure::NotFound => Outcome::NotFound,
        Failure::Argument(index) => Outcome::Argument(index),
    };
    Some(crate::libraries::CollectionBarrier {
        checked_parameters: policy.checked_parameters,
        outcome,
        inherited: false,
    })
}

//! The collection ABI role of a decoded builtin declaration, read at the provider boundary.

use crate::jvm::classpath::Classpath;
use crate::types::TypeName;

/// JVM collection ABI role of one exact decoded Kotlin builtin declaration. This normalization is
/// deliberately at the provider boundary: consumers carry the typed role attached to the selected
/// declaration and never compare a call, override, bridge, or emitted method spelling.
pub(super) fn collection_barrier_role(
    classpath: &Classpath,
    owner: TypeName,
    source_name: &str,
    descriptor: &str,
) -> Option<crate::libraries::CollectionBarrier> {
    use crate::jvm::mapped_builtin_declarations::CollectionBridgeFailure as Failure;
    use crate::libraries::CollectionBarrierOutcome as Outcome;
    let policy = classpath.collection_bridge_policy_name(
        owner,
        source_name,
        descriptor,
        crate::jvm::mapped_builtin_declarations::MappedBuiltinMemberKind::Function,
    )?;
    let outcome = match policy.failure {
        Failure::False => Outcome::False,
        Failure::Null => Outcome::Null,
        Failure::NotFound => Outcome::NotFound,
        Failure::Argument(_) => return None,
    };
    Some(crate::libraries::CollectionBarrier {
        checked_parameters: policy.checked_parameters,
        outcome,
    })
}

/// Whether kotlinc passes the one argument of this exact decoded builtin declaration erased, as the
/// JVM `Object` it is declared as: a call to such a member asserts no argument.
pub(super) fn collection_erases_argument(
    classpath: &Classpath,
    owner: TypeName,
    source_name: &str,
    descriptor: &str,
) -> bool {
    classpath
        .collection_bridge_policy_name(
            owner,
            source_name,
            descriptor,
            crate::jvm::mapped_builtin_declarations::MappedBuiltinMemberKind::Function,
        )
        .is_some_and(|policy| policy.erases_argument)
}

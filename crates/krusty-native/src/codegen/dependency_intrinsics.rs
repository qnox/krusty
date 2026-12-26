//! Positive declaration capabilities shared by dependency planning and Native emission.

use krusty::libraries::{
    CompilerIntrinsic, ListStorageConstruction, ScalarComparison, ScalarInstruction,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DependencyOperation {
    ListStorage(ListStorageConstruction),
    /// `Iterable<T>.toList()`, answered by the runtime's read-only list.
    IterableToList,
    StringPlus,
    /// `String.compareTo(String)`, the lexicographic order of the two strings' UTF-16 units.
    StringCompare,
    /// A builtin scalar's own `hashCode()`, which Kotlin fixes per scalar type.
    PrimitiveHashCode,
    /// A primitive iterator's own `next()` (`IntIterator.next(): Int`). The runtime's iteration
    /// protocol answers it through the receiver's descriptor, as it answers `Iterator.next`.
    PrimitiveIteratorNext,
    ResultFailureException,
    /// The stdlib's assertion switches, which the build answers: off, as in kotlinc-native's
    /// default build.
    AssertionSwitch,
    /// One integral scalar's own equality of two operands of the same type.
    ScalarEquality,
}

pub(super) fn operation_plan(operation: CompilerIntrinsic) -> Option<DependencyOperation> {
    match operation {
        CompilerIntrinsic::ListStorageConstruction(plan) => {
            Some(DependencyOperation::ListStorage(plan))
        }
        CompilerIntrinsic::IterableToList => Some(DependencyOperation::IterableToList),
        CompilerIntrinsic::StringPlus => Some(DependencyOperation::StringPlus),
        CompilerIntrinsic::StringCompare => Some(DependencyOperation::StringCompare),
        CompilerIntrinsic::PrimitiveHashCode => Some(DependencyOperation::PrimitiveHashCode),
        CompilerIntrinsic::PrimitiveIteratorNext => {
            Some(DependencyOperation::PrimitiveIteratorNext)
        }
        CompilerIntrinsic::ResultFailureException => {
            Some(DependencyOperation::ResultFailureException)
        }
        CompilerIntrinsic::AssertionSwitch => Some(DependencyOperation::AssertionSwitch),
        CompilerIntrinsic::ScalarInstruction(ScalarInstruction::Compare(
            ScalarComparison::Equal,
        )) => Some(DependencyOperation::ScalarEquality),
        _ => None,
    }
}

/// Whether a program that asks for kotlinc-native's runtime calls the standard library's own body
/// for `operation`, where this runtime otherwise answers with a faster form of its own.
pub(super) fn runs_the_standard_library_body(
    operation: CompilerIntrinsic,
    reference: krusty::kotlin_version::ReferenceProfile,
) -> bool {
    operation == CompilerIntrinsic::IterableToList
        && reference.has(krusty::kotlin_version::Quirk::IterableToListRunsTheStandardLibraryBody)
}

/// The operation of a selected dependency declaration. Platform providers can preserve an
/// ordinary physical call while publishing its language role for targets with their own values.
pub(super) fn declaration_operation(
    intrinsic: Option<CompilerIntrinsic>,
    role: Option<krusty::types::SemanticCallRole>,
    reference: krusty::kotlin_version::ReferenceProfile,
) -> Option<DependencyOperation> {
    match intrinsic {
        Some(intrinsic) if runs_the_standard_library_body(intrinsic, reference) => None,
        Some(intrinsic) => operation_plan(intrinsic),
        None => match role {
            Some(krusty::types::SemanticCallRole::KotlinStringCompareTo) => {
                Some(DependencyOperation::StringCompare)
            }
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CraneliftBackend, NativeTarget};
    use krusty::backend::Backend;

    #[test]
    fn klib_target_string_plus_is_a_native_dependency_capability() {
        for &target in NativeTarget::ALL {
            assert!(CraneliftBackend::new(target)
                .realizes_dependency_intrinsic(CompilerIntrinsic::StringPlus));
        }
    }

    #[test]
    fn klib_assertion_switches_are_a_native_dependency_capability() {
        for &target in NativeTarget::ALL {
            assert!(CraneliftBackend::new(target)
                .realizes_dependency_intrinsic(CompilerIntrinsic::AssertionSwitch));
        }
    }

    #[test]
    fn klib_string_compare_is_a_native_dependency_capability() {
        for &target in NativeTarget::ALL {
            assert!(CraneliftBackend::new(target)
                .realizes_dependency_intrinsic(CompilerIntrinsic::StringCompare));
        }
    }

    #[test]
    fn a_platform_string_comparison_role_selects_the_same_native_operation() {
        use krusty::types::SemanticCallRole;
        let reference = default_reference();
        assert_eq!(
            declaration_operation(
                None,
                Some(SemanticCallRole::KotlinStringCompareTo),
                reference
            ),
            operation_plan(CompilerIntrinsic::StringCompare)
        );
        assert_eq!(declaration_operation(None, None, reference), None);
    }

    fn default_reference() -> krusty::kotlin_version::ReferenceProfile {
        krusty::kotlin_version::ReferenceProfile::of_release(
            krusty::kotlin_version::environment_release(),
        )
    }

    /// `Iterable<T>.toList()` is the runtime's own answer, and the standard library's body again
    /// where the program asks for kotlinc-native's runtime, in the lowering and in the backend's
    /// answer about which bodies it needs.
    #[test]
    fn iterable_to_list_is_the_runtimes_unless_the_program_asks_for_the_library_body() {
        use krusty::kotlin_version::{QuirkFixes, QuirkKind, ReferenceProfile};
        let default = default_reference();
        let asked =
            ReferenceProfile::new(default.release(), QuirkFixes::all(QuirkKind::NativeRuntime));
        let to_list = CompilerIntrinsic::IterableToList;
        assert_eq!(
            declaration_operation(Some(to_list), None, default),
            Some(DependencyOperation::IterableToList)
        );
        assert_eq!(declaration_operation(Some(to_list), None, asked), None);
        for &target in NativeTarget::ALL {
            assert!(CraneliftBackend::new(target).realizes_dependency_intrinsic(to_list));
            assert!(CraneliftBackend::new(target)
                .with_reference(default)
                .realizes_dependency_intrinsic(to_list));
            let reproducing = CraneliftBackend::new(target).with_reference(asked);
            assert!(!reproducing.realizes_dependency_intrinsic(to_list));
            assert!(reproducing.realizes_dependency_intrinsic(CompilerIntrinsic::StringPlus));
        }
    }

    #[test]
    fn klib_primitive_hash_code_is_a_native_dependency_capability() {
        for &target in NativeTarget::ALL {
            assert!(CraneliftBackend::new(target)
                .realizes_dependency_intrinsic(CompilerIntrinsic::PrimitiveHashCode));
        }
    }

    #[test]
    fn klib_primitive_iterator_next_is_a_native_dependency_capability() {
        assert_eq!(
            operation_plan(CompilerIntrinsic::PrimitiveIteratorNext),
            Some(DependencyOperation::PrimitiveIteratorNext)
        );
        for &target in NativeTarget::ALL {
            assert!(CraneliftBackend::new(target)
                .realizes_dependency_intrinsic(CompilerIntrinsic::PrimitiveIteratorNext));
        }
    }

    #[test]
    fn klib_result_failure_exception_is_a_native_dependency_capability() {
        for &target in NativeTarget::ALL {
            assert!(CraneliftBackend::new(target)
                .realizes_dependency_intrinsic(CompilerIntrinsic::ResultFailureException));
        }
    }

    #[test]
    fn library_algorithm_adapters_are_not_native_dependency_capabilities() {
        for &target in NativeTarget::ALL {
            let backend = CraneliftBackend::new(target);
            for operation in [
                CompilerIntrinsic::TextTrim,
                CompilerIntrinsic::CollectionSizeOrDefault,
                CompilerIntrinsic::ResultFailure(krusty::libraries::ResultFailureIntrinsic::Create),
                CompilerIntrinsic::UnsignedDivide {
                    operand: krusty::types::Ty::Int,
                },
                CompilerIntrinsic::UnsignedRemainder {
                    operand: krusty::types::Ty::Int,
                },
            ] {
                assert!(
                    !backend.realizes_dependency_intrinsic(operation),
                    "{target:?}: {operation:?}"
                );
            }
        }
    }
}

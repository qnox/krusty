//! Positive declaration capabilities shared by dependency planning and Native emission.

use krusty::libraries::{
    CompilerIntrinsic, ListStorageConstruction, ScalarComparison, ScalarInstruction,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DependencyOperation {
    ListStorage(ListStorageConstruction),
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
    /// One scalar load or store at the address of a `NativePointed` operand, which
    /// `kotlinx.cinterop.nativeMemUtils` declares as its own implementation.
    NativeMemory(krusty::libraries::NativeMemoryAccess),
    /// The byte width of this target's pointers.
    NativePointerSize,
}

pub(super) fn operation_plan(operation: CompilerIntrinsic) -> Option<DependencyOperation> {
    match operation {
        CompilerIntrinsic::ListStorageConstruction(plan) => {
            Some(DependencyOperation::ListStorage(plan))
        }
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
        CompilerIntrinsic::NativeMemory(access) => Some(DependencyOperation::NativeMemory(access)),
        CompilerIntrinsic::NativePointerSize => Some(DependencyOperation::NativePointerSize),
        _ => None,
    }
}

/// The operation of a selected dependency declaration. Platform providers can preserve an
/// ordinary physical call while publishing its language role for targets with their own values.
pub(super) fn declaration_operation(
    intrinsic: Option<CompilerIntrinsic>,
    role: Option<krusty::types::SemanticCallRole>,
) -> Option<DependencyOperation> {
    match intrinsic {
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
    fn klib_native_memory_accesses_are_a_native_dependency_capability() {
        use krusty::libraries::{NativeMemoryAccess, NativeMemoryScalar};
        let access = NativeMemoryAccess::Read(NativeMemoryScalar::Int);
        assert_eq!(
            operation_plan(CompilerIntrinsic::NativeMemory(access)),
            Some(DependencyOperation::NativeMemory(access))
        );
        for &target in NativeTarget::ALL {
            assert!(CraneliftBackend::new(target)
                .realizes_dependency_intrinsic(CompilerIntrinsic::NativeMemory(access)));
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
        assert_eq!(
            declaration_operation(None, Some(SemanticCallRole::KotlinStringCompareTo)),
            operation_plan(CompilerIntrinsic::StringCompare)
        );
        assert_eq!(declaration_operation(None, None), None);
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

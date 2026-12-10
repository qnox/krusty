//! Compiler-owned storage roles for authenticated platform exception declarations.

use crate::types::{type_name, Ty, TypeName};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeExceptionKind {
    Throwable,
    Exception,
    RuntimeException,
    IndexOutOfBounds,
    NullPointer,
    IllegalState,
    IllegalArgument,
    UnsupportedOperation,
    Arithmetic,
    NumberFormat,
    ClassCast,
    NoSuchElement,
    ConcurrentModification,
    UninitializedPropertyAccess,
    NoWhenBranchMatched,
    Error,
    Assertion,
    ExceptionInInitializer,
    NoClassDefFound,
}

impl RuntimeExceptionKind {
    const ALL: [Self; 19] = [
        Self::Throwable,
        Self::Exception,
        Self::RuntimeException,
        Self::IndexOutOfBounds,
        Self::NullPointer,
        Self::IllegalState,
        Self::IllegalArgument,
        Self::UnsupportedOperation,
        Self::Arithmetic,
        Self::NumberFormat,
        Self::ClassCast,
        Self::NoSuchElement,
        Self::ConcurrentModification,
        Self::UninitializedPropertyAccess,
        Self::NoWhenBranchMatched,
        Self::Error,
        Self::Assertion,
        Self::ExceptionInInitializer,
        Self::NoClassDefFound,
    ];

    /// The role whose language-runtime declaration is `classifier`, if any.
    pub fn of(classifier: TypeName) -> Option<Self> {
        Self::classifiers()
            .iter()
            .position(|candidate| *candidate == classifier)
            .map(|index| Self::ALL[index])
    }

    /// Each role's classifier, in `ALL` order, interned once.
    fn classifiers() -> &'static [TypeName; 19] {
        static CLASSIFIERS: OnceLock<[TypeName; 19]> = OnceLock::new();
        CLASSIFIERS.get_or_init(|| Self::ALL.map(|kind| type_name(kind.spelling())))
    }

    /// `AssertionError(Any?)` renders its operand as the message and also uses it as the cause
    /// when it is a Throwable. The declared constructor parameter selects this shared rule.
    pub fn takes_object_message(self, parameter: Ty) -> bool {
        self == Self::Assertion && parameter == Ty::nullable(Ty::obj("kotlin/Any"))
    }

    /// The language-runtime declaration this storage operation requires. A classifier at this
    /// identity still needs the authenticated role; the identity alone grants no representation.
    pub fn classifier(self) -> TypeName {
        Self::classifiers()[self as usize]
    }

    fn spelling(self) -> &'static str {
        match self {
            Self::Throwable => "kotlin/Throwable",
            Self::Exception => "kotlin/Exception",
            Self::RuntimeException => "kotlin/RuntimeException",
            Self::IndexOutOfBounds => "kotlin/IndexOutOfBoundsException",
            Self::NullPointer => "kotlin/NullPointerException",
            Self::IllegalState => "kotlin/IllegalStateException",
            Self::IllegalArgument => "kotlin/IllegalArgumentException",
            Self::UnsupportedOperation => "kotlin/UnsupportedOperationException",
            Self::Arithmetic => "kotlin/ArithmeticException",
            Self::NumberFormat => "kotlin/NumberFormatException",
            Self::ClassCast => "kotlin/ClassCastException",
            Self::NoSuchElement => "kotlin/NoSuchElementException",
            Self::ConcurrentModification => "kotlin/ConcurrentModificationException",
            Self::UninitializedPropertyAccess => "kotlin/UninitializedPropertyAccessException",
            Self::NoWhenBranchMatched => "kotlin/NoWhenBranchMatchedException",
            Self::Error => "kotlin/Error",
            Self::Assertion => "kotlin/AssertionError",
            Self::ExceptionInInitializer => "kotlin/ExceptionInInitializerError",
            Self::NoClassDefFound => "kotlin/NoClassDefFoundError",
        }
    }
}

/// Whether an authenticated object-taking assertion constructor keeps a null operand as an
/// absent message. Native and Wasm call this at the message rendering boundary.
pub fn null_assertion_message_is_absent(profile: crate::kotlin_version::ReferenceProfile) -> bool {
    profile.has(crate::kotlin_version::Quirk::NullAssertionErrorObjectMessageIsAbsent)
}

/// Storage authority is separate from executable constructor authority. The parent comes from
/// the selected declaration's metadata, never from the exception's role or source spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeExceptionLayout {
    pub kind: RuntimeExceptionKind,
    pub parent: Option<TypeName>,
}

#[cfg(test)]
mod tests {
    use super::RuntimeExceptionKind;

    /// Every role is found through its own classifier. The match is exhaustive, so a new role
    /// does not compile here until it gets a position, and then fails until `ALL` lists it.
    #[test]
    fn every_role_is_found_by_its_classifier() {
        let position = |kind: RuntimeExceptionKind| match kind {
            RuntimeExceptionKind::Throwable => 0,
            RuntimeExceptionKind::Exception => 1,
            RuntimeExceptionKind::RuntimeException => 2,
            RuntimeExceptionKind::IndexOutOfBounds => 3,
            RuntimeExceptionKind::NullPointer => 4,
            RuntimeExceptionKind::IllegalState => 5,
            RuntimeExceptionKind::IllegalArgument => 6,
            RuntimeExceptionKind::UnsupportedOperation => 7,
            RuntimeExceptionKind::Arithmetic => 8,
            RuntimeExceptionKind::NumberFormat => 9,
            RuntimeExceptionKind::ClassCast => 10,
            RuntimeExceptionKind::NoSuchElement => 11,
            RuntimeExceptionKind::ConcurrentModification => 12,
            RuntimeExceptionKind::UninitializedPropertyAccess => 13,
            RuntimeExceptionKind::NoWhenBranchMatched => 14,
            RuntimeExceptionKind::Error => 15,
            RuntimeExceptionKind::Assertion => 16,
            RuntimeExceptionKind::ExceptionInInitializer => 17,
            RuntimeExceptionKind::NoClassDefFound => 18,
        };
        let positions: Vec<usize> = RuntimeExceptionKind::ALL
            .into_iter()
            .map(position)
            .collect();
        assert!(RuntimeExceptionKind::ALL
            .into_iter()
            .all(|kind| position(kind) == kind as usize));
        assert_eq!(positions, (0..19).collect::<Vec<_>>());
        for kind in RuntimeExceptionKind::ALL {
            assert_eq!(kind.classifier(), crate::types::type_name(kind.spelling()));
            assert_eq!(RuntimeExceptionKind::of(kind.classifier()), Some(kind));
        }
    }
}

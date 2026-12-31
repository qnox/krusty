//! Kotlin visibility permissiveness ordering for override checks (`Visibilities.compare`).

use super::Visibility;

impl Visibility {
    /// kotlinc's `Visibilities.compare`: how permissive `self` is next to `other`, `None` when
    /// neither is the more permissive. `private` is below `internal` and `protected`, which are
    /// incomparable with each other, and every one of them is below `public`. A Java
    /// package-private declaration has no place in that order.
    pub fn compare_permissiveness(self, other: Self) -> Option<std::cmp::Ordering> {
        fn rank(visibility: Visibility) -> Option<u8> {
            match visibility {
                Visibility::Private => Some(0),
                Visibility::Internal | Visibility::Protected => Some(1),
                Visibility::Public => Some(2),
                Visibility::PackagePrivate => None,
            }
        }
        if self == other {
            return Some(std::cmp::Ordering::Equal);
        }
        let (own, other) = (rank(self)?, rank(other)?);
        (own != other).then(|| own.cmp(&other))
    }

    /// The Kotlin visibility a declaration is compared as: a Java declaration with no access
    /// modifier is `protected` (`JavaVisibilities.PackageVisibility.normalize()`).
    pub fn normalized(self) -> Self {
        match self {
            Self::PackagePrivate => Self::Protected,
            visibility => visibility,
        }
    }

    /// The visibility of a constructor declared with `self` in a class that is or is not sealed:
    /// a sealed class's constructors are protected unless declared private.
    pub fn constructor_of(self, class_is_sealed: bool) -> Self {
        match self {
            Self::Private => Self::Private,
            _ if class_is_sealed => Self::Protected,
            declared => declared,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Visibility::{self, Internal, PackagePrivate, Private, Protected, Public};

    #[test]
    fn visibilities_compare_like_kotlinc() {
        use std::cmp::Ordering::{Equal, Greater, Less};
        let order = [
            (Public, Public, Some(Equal)),
            (Public, Protected, Some(Greater)),
            (Public, Internal, Some(Greater)),
            (Public, Private, Some(Greater)),
            (Protected, Public, Some(Less)),
            (Internal, Public, Some(Less)),
            (Private, Public, Some(Less)),
            (Protected, Private, Some(Greater)),
            (Internal, Private, Some(Greater)),
            (Private, Protected, Some(Less)),
            (Private, Internal, Some(Less)),
            (Protected, Internal, None),
            (Internal, Protected, None),
            (Protected, Protected, Some(Equal)),
            (PackagePrivate, Public, None),
            (Public, PackagePrivate, None),
        ];
        for (first, second, expected) in order {
            assert_eq!(
                first.compare_permissiveness(second),
                expected,
                "{first:?} against {second:?}"
            );
        }
    }
}

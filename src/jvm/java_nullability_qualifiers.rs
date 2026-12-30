//! Qualified identities that Kotlin recognizes as Java nullability qualifiers.
//!
//! Java source headers and classfiles are separate providers. Both resolve an annotation to one
//! interned JVM classifier identity before consulting this table, then publish the same
//! [`JavaNullability`] fact. The table is kotlinc's `JavaNullabilityAnnotationSettings`. Descriptor
//! parsing stays at the classfile boundary; source spellings stay in the Java parser until the
//! source-stub provider resolves them through its imports.

use std::sync::OnceLock;

use crate::types::{existing_type_name, type_name, TypeName};

#[derive(krusty_core::canonical::Canonical, Clone, Copy, Debug, PartialEq, Eq)]
pub enum JavaNullability {
    NotNull,
    Nullable,
}

/// A recognized qualifier and whether its Java declaration permits declaration-site use. Checker
/// Framework's qualifiers are type-use-only; JetBrains qualifiers also apply to member/parameter
/// declarations, which matters when an array component and its declaration have different paths.
#[derive(Clone, Copy)]
pub(crate) struct NullabilityQualifier {
    pub(crate) nullability: JavaNullability,
    pub(crate) permits_declaration_site: bool,
}

/// The descriptor of JSR-305's `@javax.annotation.Nullable`.
pub(crate) const JSR305_NULLABLE_DESCRIPTOR: &str = "Ljavax/annotation/Nullable;";

/// What a recognized annotation states: kotlinc's `NOT_NULL_ANNOTATIONS` and `NULLABLE_ANNOTATIONS`
/// state it by identity, JSR-305's `javax.annotation.Nonnull` by its `when` element.
#[derive(Clone, Copy)]
enum Stated {
    NotNull,
    Nullable,
    JavaxWhen,
}

/// The qualifier `identity` states. `when` is the constant of the application's `when` element,
/// which only `javax.annotation.Nonnull` reads: `MAYBE` and `NEVER` are nullable, and `UNKNOWN`
/// leaves the type flexible.
pub(crate) fn nullability_qualifier(
    identity: TypeName,
    when: Option<&str>,
) -> Option<NullabilityQualifier> {
    let &(_, stated, permits_declaration_site) = qualifiers()
        .iter()
        .find(|(qualifier, ..)| *qualifier == identity)?;
    let nullability = match stated {
        Stated::NotNull => JavaNullability::NotNull,
        Stated::Nullable => JavaNullability::Nullable,
        Stated::JavaxWhen => match when {
            None | Some("ALWAYS") => JavaNullability::NotNull,
            Some("MAYBE" | "NEVER") => JavaNullability::Nullable,
            Some(_) => return None,
        },
    };
    Some(NullabilityQualifier {
        nullability,
        permits_declaration_site,
    })
}

/// The annotations kotlinc reports at `strict` by default. Those it only warns about
/// (`androidx.annotation.RecentlyNullable` and `RecentlyNonNull`) leave the type flexible.
const QUALIFIERS: &[(&str, Stated, bool)] = {
    use Stated::{JavaxWhen, NotNull, Nullable};
    &[
        ("org/jetbrains/annotations/NotNull", NotNull, true),
        ("org/jetbrains/annotations/Nullable", Nullable, true),
        ("javax/annotation/Nonnull", JavaxWhen, true),
        ("javax/annotation/Nullable", Nullable, true),
        ("javax/annotation/CheckForNull", Nullable, true),
        ("jakarta/annotation/Nonnull", NotNull, true),
        ("jakarta/annotation/Nullable", Nullable, true),
        ("android/annotation/NonNull", NotNull, true),
        ("android/annotation/Nullable", Nullable, true),
        ("androidx/annotation/NonNull", NotNull, true),
        ("androidx/annotation/Nullable", Nullable, true),
        ("android/support/annotation/NonNull", NotNull, true),
        ("android/support/annotation/Nullable", Nullable, true),
        ("com/android/annotations/NonNull", NotNull, true),
        ("com/android/annotations/Nullable", Nullable, true),
        ("edu/umd/cs/findbugs/annotations/NonNull", NotNull, true),
        ("edu/umd/cs/findbugs/annotations/Nullable", Nullable, true),
        (
            "edu/umd/cs/findbugs/annotations/PossiblyNull",
            Nullable,
            true,
        ),
        (
            "edu/umd/cs/findbugs/annotations/CheckForNull",
            Nullable,
            true,
        ),
        ("io/reactivex/annotations/NonNull", NotNull, true),
        ("io/reactivex/annotations/Nullable", Nullable, true),
        ("io/reactivex/rxjava3/annotations/NonNull", NotNull, true),
        ("io/reactivex/rxjava3/annotations/Nullable", Nullable, true),
        ("lombok/NonNull", NotNull, true),
        (
            "org/checkerframework/checker/nullness/compatqual/NonNullDecl",
            NotNull,
            true,
        ),
        (
            "org/checkerframework/checker/nullness/compatqual/NullableDecl",
            Nullable,
            true,
        ),
        (
            "org/checkerframework/checker/nullness/qual/NonNull",
            NotNull,
            false,
        ),
        (
            "org/checkerframework/checker/nullness/qual/Nullable",
            Nullable,
            false,
        ),
        ("org/eclipse/jdt/annotation/NonNull", NotNull, false),
        ("org/eclipse/jdt/annotation/Nullable", Nullable, false),
        ("org/jspecify/annotations/NonNull", NotNull, false),
        ("org/jspecify/annotations/Nullable", Nullable, false),
        ("org/jspecify/nullness/NonNull", NotNull, false),
        ("org/jspecify/nullness/Nullable", Nullable, false),
    ]
};

/// The recognized qualifier identities, interned once. A classfile reader asks about every
/// annotation of every member, so the table must not re-intern its own names on each question.
fn qualifiers() -> &'static [(TypeName, Stated, bool)] {
    static INTERNED: OnceLock<Vec<(TypeName, Stated, bool)>> = OnceLock::new();
    INTERNED.get_or_init(|| {
        QUALIFIERS
            .iter()
            .map(|&(internal, stated, declaration)| (type_name(internal), stated, declaration))
            .collect()
    })
}

/// Resolve a classfile annotation descriptor into the same qualified identity used by the Java
/// source provider. A descriptor is external JVM serialization, so this text conversion belongs at
/// this boundary and never becomes semantic lookup input afterward. The qualifier identities are
/// interned before the descriptor is looked up, so a descriptor whose identity was never interned
/// names none of them and is answered without interning it.
pub(crate) fn descriptor_nullability(
    descriptor: &str,
    when: Option<&str>,
) -> Option<(TypeName, NullabilityQualifier)> {
    let internal = descriptor.strip_prefix('L')?.strip_suffix(';')?;
    // Intern the qualifier table before the lookup. A descriptor whose identity was never interned
    // names none of them and must not be interned by the question itself.
    let _ = qualifiers();
    let identity = existing_type_name(internal)?;
    nullability_qualifier(identity, when).map(|facts| (identity, facts))
}

#[cfg(test)]
mod tests {
    use super::{descriptor_nullability, JavaNullability};
    use crate::types::existing_type_name;

    #[test]
    fn descriptors_resolve_to_the_recognized_qualifiers_without_interning_others() {
        let recognized = [
            (
                "Lorg/jetbrains/annotations/NotNull;",
                JavaNullability::NotNull,
                true,
            ),
            (
                "Lorg/jetbrains/annotations/Nullable;",
                JavaNullability::Nullable,
                true,
            ),
            (
                "Lorg/checkerframework/checker/nullness/qual/NonNull;",
                JavaNullability::NotNull,
                false,
            ),
            (
                "Lorg/checkerframework/checker/nullness/qual/Nullable;",
                JavaNullability::Nullable,
                false,
            ),
        ];
        for (descriptor, nullability, permits_declaration_site) in recognized {
            let (_, qualifier) = descriptor_nullability(descriptor, None).expect(descriptor);
            assert_eq!(qualifier.nullability, nullability, "{descriptor}");
            assert_eq!(
                qualifier.permits_declaration_site, permits_declaration_site,
                "{descriptor}"
            );
        }

        let unrecognized = "nullability/qualifier/test/NeverInterned";
        assert!(descriptor_nullability(&format!("L{unrecognized};"), None).is_none());
        assert_eq!(existing_type_name(unrecognized), None);
        assert!(descriptor_nullability("I", None).is_none());
    }
}

//! `VersionRequirement` records: which compiler or language version a reader must have to consume a
//! declaration. A class or package owns one `VersionRequirementTable` (f32); a declaration refers to
//! its entries by index (`version_requirement`, f31). Equal requirements share one entry, in the
//! order of their first use, as kotlinc's `MutableVersionRequirementTable` does.

use super::protobuf::Pb;
use crate::kotlin_version::{Quirk, ReferenceProfile};

/// `ProtoBuf.VersionRequirement.VersionKind`. `LanguageVersion` is the proto default and omitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VersionKind {
    LanguageVersion = 0,
    CompilerVersion = 1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VersionRequirement {
    pub major: u8,
    pub minor: u8,
    pub patch: u8,
    pub kind: VersionKind,
}

impl VersionRequirement {
    pub const fn language(major: u8, minor: u8, patch: u8) -> Self {
        VersionRequirement {
            major,
            minor,
            patch,
            kind: VersionKind::LanguageVersion,
        }
    }

    pub const fn compiler(major: u8, minor: u8, patch: u8) -> Self {
        VersionRequirement {
            major,
            minor,
            patch,
            kind: VersionKind::CompilerVersion,
        }
    }

    fn encode(self) -> Pb {
        let VersionRequirement {
            major,
            minor,
            patch,
            kind,
        } = self;
        let mut requirement = Pb::new();
        // The compact word is `major:3 | minor:4 | patch:7`; a larger component uses `version_full`.
        if major <= 7 && minor <= 15 && patch <= 127 {
            requirement.field_varint(
                1,
                u64::from(major) | (u64::from(minor) << 3) | (u64::from(patch) << 7),
            );
        } else {
            requirement.field_varint(
                2,
                u64::from(major) | (u64::from(minor) << 8) | (u64::from(patch) << 16),
            );
        }
        if kind != VersionKind::LanguageVersion {
            requirement.field_varint(6, kind as u64);
        }
        requirement
    }
}

/// Since Kotlin 1.4 an inline function checks its parameters with `Intrinsics.checkNotNullParameter`,
/// which compilers older than 1.3.50 cannot inline through a functional parameter.
pub const INLINE_PARAMETER_NULL_CHECK: VersionRequirement = VersionRequirement::compiler(1, 3, 50);

/// Definitely-non-null types (`T & Any`) became a stable metadata shape in Kotlin 1.7. A
/// declaration that uses the shape names this language requirement so an older metadata reader
/// does not silently interpret it as an ordinary type-parameter occurrence.
pub(crate) const DEFINITELY_NON_NULL_TYPE: VersionRequirement =
    VersionRequirement::language(1, 7, 0);

/// A type alias declared in a classifier. kotlinc 2.4.21 records language 2.3 on that alias so an
/// older reader does not treat the nested name as a package alias.
pub(crate) const NESTED_TYPE_ALIAS: VersionRequirement = VersionRequirement::language(2, 3, 0);

/// Whether one declaration's source spelling contains an explicit definitely-non-null occurrence.
/// This fact cannot be recovered from the semantic `Ty`: `<T : Any> T` has the same tightened
/// occurrence bound but must not acquire the language requirement.
pub(crate) fn spelling_contains_definitely_non_null_type(
    spelling: &crate::spelling::Spelled,
) -> bool {
    spelling.definitely_non_null
        || spelling
            .alias_args
            .iter()
            .any(|(_, argument)| spelling_contains_definitely_non_null_type(argument))
        || spelling
            .args
            .iter()
            .any(spelling_contains_definitely_non_null_type)
}

pub fn needs_definitely_non_null_type(spellings: &crate::spelling::DeclaredSpellings) -> bool {
    spelling_contains_definitely_non_null_type(&spellings.ret)
        || spelling_contains_definitely_non_null_type(&spellings.receiver)
        || spellings
            .params
            .iter()
            .any(spelling_contains_definitely_non_null_type)
        || spellings
            .type_param_bounds
            .iter()
            .flatten()
            .any(spelling_contains_definitely_non_null_type)
}

/// Whether a resolved semantic type contains an inferred or written definitely-non-null occurrence.
pub fn type_contains_definitely_non_null_type(ty: crate::types::Ty) -> bool {
    use crate::types::TyKind;
    match ty.kind() {
        TyKind::DefinitelyNotNull(_) => true,
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner)
        | TyKind::RawProjection(inner) => type_contains_definitely_non_null_type(inner),
        TyKind::Obj(_, arguments) => arguments
            .iter()
            .copied()
            .any(type_contains_definitely_non_null_type),
        TyKind::Fun(signature) => {
            signature
                .params
                .iter()
                .copied()
                .any(type_contains_definitely_non_null_type)
                || type_contains_definitely_non_null_type(signature.ret)
        }
        TyKind::Intersection(parts) => parts
            .iter()
            .copied()
            .any(type_contains_definitely_non_null_type),
        _ => false,
    }
}

/// Whether a declaration needs the Kotlin 1.7 `DEFINITELY_NOT_NULL_TYPE` requirement from either its
/// source spellings or any resolved signature type it encodes.
pub fn declaration_needs_definitely_non_null_type(
    spellings: &crate::spelling::DeclaredSpellings,
    types: impl IntoIterator<Item = crate::types::Ty>,
) -> bool {
    needs_definitely_non_null_type(spellings)
        || types
            .into_iter()
            .any(type_contains_definitely_non_null_type)
}

/// kotlinc's `FirJvmSerializerExtension.needsInlineParameterNullCheckRequirement`: a named, non-private,
/// non-suspend inline function with a value parameter or extension receiver of a function type
/// (`has_function_typed_parameter`, the checker's fact), when parameter assertions are generated.
/// Property accessors never qualify.
pub fn needs_inline_parameter_null_check(
    function_flags: u64,
    has_function_typed_parameter: bool,
    param_assertions: bool,
) -> bool {
    use super::function_flags::{IS_INLINE, IS_SUSPEND, VISIBILITY_MASK, VISIBILITY_PRIVATE};
    param_assertions
        && has_function_typed_parameter
        && function_flags & IS_INLINE != 0
        && function_flags & IS_SUSPEND == 0
        && function_flags & VISIBILITY_MASK != VISIBILITY_PRIVATE
}

#[derive(Default)]
pub struct VersionRequirementTable {
    entries: Vec<VersionRequirement>,
    omit_definitely_non_null: bool,
}

impl VersionRequirementTable {
    pub(crate) fn for_reference(reference: ReferenceProfile) -> Self {
        Self {
            // Kotlin 2.5 keeps the type flag and drops its Kotlin 1.7 requirement.
            omit_definitely_non_null: !reference
                .has(Quirk::DefinitelyNonNullTypeHasVersionRequirement),
            ..Self::default()
        }
    }

    pub(crate) fn write_definitely_non_null(&mut self, declaration: &mut Pb, present: bool) {
        if present && !self.omit_definitely_non_null {
            declaration.field_varint(31, self.index(DEFINITELY_NON_NULL_TYPE));
        }
    }

    /// The table index of `requirement`, appending it on first use.
    pub fn index(&mut self, requirement: VersionRequirement) -> u64 {
        let index = match self.entries.iter().position(|&entry| entry == requirement) {
            Some(index) => index,
            None => {
                self.entries.push(requirement);
                self.entries.len() - 1
            }
        };
        index as u64
    }

    /// The `VersionRequirementTable` message, or `None` when no declaration required anything.
    pub fn encode(&self) -> Option<Pb> {
        (!self.entries.is_empty()).then(|| {
            let mut table = Pb::new();
            for &entry in &self.entries {
                table.repeated_message(1, &entry.encode());
            }
            table
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::function_flags::IS_INLINE;

    const PUBLIC_FINAL: u64 = 6;

    #[test]
    fn disabled_parameter_assertions_drop_the_requirement() {
        let inline = PUBLIC_FINAL | IS_INLINE;
        assert!(needs_inline_parameter_null_check(inline, true, true));
        assert!(!needs_inline_parameter_null_check(inline, true, false));
        assert!(!needs_inline_parameter_null_check(inline, false, true));
    }

    /// kotlinc 2.4.20 writes `VersionRequirementTable { requirement { version: 6425, version_kind:
    /// COMPILER_VERSION } }` for the inline null-check requirement, once however many use it.
    #[test]
    fn equal_requirements_share_one_entry() {
        let mut table = VersionRequirementTable::default();
        assert_eq!(table.index(INLINE_PARAMETER_NULL_CHECK), 0);
        assert_eq!(table.index(VersionRequirement::compiler(1, 4, 0)), 1);
        assert_eq!(table.index(INLINE_PARAMETER_NULL_CHECK), 0);
        let bytes = table.encode().expect("a used table encodes").into_bytes();
        assert_eq!(
            bytes,
            [0x0a, 0x05, 0x08, 0x99, 0x32, 0x30, 0x01, 0x0a, 0x04, 0x08, 0x21, 0x30, 0x01]
        );
    }

    #[test]
    fn definitely_non_null_version_requirements_follow_the_reference_release() {
        use crate::kotlin_version::KotlinVersion;

        let mut table = VersionRequirementTable::for_reference(ReferenceProfile::of_release(
            KotlinVersion::V2_4_21,
        ));
        let mut declaration = Pb::new();
        table.write_definitely_non_null(&mut declaration, true);
        assert_eq!(declaration.as_bytes(), [0xf8, 0x01, 0]);
        assert_eq!(
            table.encode().expect("a used table encodes").as_bytes(),
            [0x0a, 0x02, 0x08, 0x39]
        );

        let mut table = VersionRequirementTable::for_reference(ReferenceProfile::of_release(
            KotlinVersion::V2_5_0,
        ));
        let mut declaration = Pb::new();
        table.write_definitely_non_null(&mut declaration, true);
        assert!(declaration.as_bytes().is_empty());
        assert!(table.encode().is_none());
    }

    #[test]
    fn type_contains_definitely_non_null_detects_nested_and_direct_occurrences() {
        use crate::types::{Ty, TyKind};
        let any = Ty::obj("kotlin/Any");
        let tp = Ty::ty_param("T", Ty::nullable(any));
        let dnn = Ty::from(TyKind::DefinitelyNotNull(tp));
        let wrapped = Ty::obj_args("kotlin/collections/List", &[dnn]);
        let plain = Ty::ty_param("T", any);

        assert!(type_contains_definitely_non_null_type(dnn));
        assert!(type_contains_definitely_non_null_type(wrapped));
        assert!(!type_contains_definitely_non_null_type(plain));
        assert!(!type_contains_definitely_non_null_type(Ty::nullable(tp)));
    }
}

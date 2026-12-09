//! Kotlin @Metadata emission (protobuf payload + encoding). WIP — Phase 4b.

use crate::types::TyKind;
use protobuf::Pb;

pub mod annotation_defaults;
pub mod annotation_value;
pub mod annotations;
pub use annotations::{AccessorMetadataAnnotations, MetadataAnnotations, NO_ANNOTATIONS};
pub mod builder;
pub mod class_builder;
pub mod class_declarations;
pub mod class_id;
pub mod classifier_applications;
pub(crate) mod classifier_inventory;
pub(crate) mod contract_decoder;
pub mod declaration_approximation;
pub(crate) mod declaration_flags;
pub mod declaration_records;
pub mod decode;
pub mod encoding;
#[cfg(any(test, feature = "test-support"))]
pub mod fragment_text;
pub mod id_signature;
pub mod klib_fragment;
pub mod klib_ir;
pub mod lambda_function;
pub mod local_classifiers;
pub mod local_properties;
pub(crate) mod member_order;
pub mod module;
pub mod protobuf;
pub mod semantic;
mod value_parameter_flags;
pub use value_parameter_flags::DeclaredValueParameter;
pub mod type_encoder;
pub use type_encoder::MetadataTypeLookups;
pub use type_encoder::{ClassifierApplication, ClassifierApplications, InnerClassifier};
pub mod version_requirements;

/// `ProtoBuf.Constructor.flags` bits a writer sets beyond visibility.
pub(crate) mod constructor_flags {
    /// Low bit of the 2-bit `ReturnValueStatus` field (bits 6-7), which follows
    /// `hasNonStableParameterNames` (bit 5).
    pub const RETURN_VALUE_STATUS_SHIFT: u32 = 6;
}

/// Canonical `ProtoBuf.Property.flags` layout shared by metadata readers and writers. Property flags
/// include the declaration's two-bit MEMBER_KIND after MODALITY, so property-specific bits must not be
/// copied from the shorter Function/Class prefix. Keeping the raw schema facts here prevents the JVM
/// decoder, class encoder, and package encoder from drifting into separate numeric interpretations.
pub(crate) mod function_flags {
    /// Visibility occupies bits 1-3; PRIVATE is 1.
    pub const VISIBILITY_MASK: u64 = 0b1110;
    pub const VISIBILITY_PRIVATE: u64 = 1 << 1;
    pub const IS_INLINE: u64 = 1 << 10;
    /// An `external` declaration: its implementation is supplied by the target, never by a body.
    pub const IS_EXTERNAL: u64 = 1 << 12;
    pub const IS_SUSPEND: u64 = 1 << 13;
    pub const IS_EXPECT: u64 = 1 << 14;
    /// Low bit of the 2-bit `ReturnValueStatus` field (bits 16-17), which follows
    /// `hasNonStableParameterNames` (bit 15).
    pub const RETURN_VALUE_STATUS_SHIFT: u32 = 16;
    /// The schema's `isStatic` bit.
    pub const IS_STATIC: u64 = 1 << 18;
    /// Bits 6-7 are `MemberKind`. DELEGATION (2) is a function realized by `interface by`.
    pub const MEMBER_KIND_DELEGATION: u64 = 2 << 6;
    /// Both `MemberKind` bits; clearing them makes a function a DECLARATION (0).
    pub const MEMBER_KIND_MASK: u64 = 3 << 6;
}

pub(crate) mod property_read_stability;

pub(crate) mod property_flags {
    /// Public, final property with a default getter; protobuf omits field 11 at this value.
    pub const DEFAULT: u64 = 518;
    pub const VISIBILITY_MASK: u64 = 0b1110;
    pub const IS_VAR: u64 = 1 << 8;
    pub const HAS_SETTER: u64 = 1 << 10;
    pub const IS_CONST: u64 = 1 << 11;
    pub const HAS_CONSTANT: u64 = 1 << 13;
    pub const IS_EXTERNAL: u64 = 1 << 14;
    pub const MODALITY_OPEN: u64 = 1 << 4;
    /// Low bit of the 2-bit `ReturnValueStatus` field (bits 17-18).
    pub const RETURN_VALUE_STATUS_SHIFT: u32 = 17;
    pub const MODALITY_ABSTRACT: u64 = 1 << 5;
    /// `MEMBER_KIND` (bits 6-7) DELEGATION: a forwarder to an interface delegate.
    pub const MEMBER_KIND_DELEGATION: u64 = 2 << 6;
    pub const IS_LATEINIT: u64 = 1 << 12;
    pub const IS_DELEGATED: u64 = 1 << 15;
    pub const IS_EXPECT: u64 = 1 << 16;
    /// Accessor flag word bit 6: the accessor is not the compiler default.
    pub const ACCESSOR_IS_NOT_DEFAULT: u64 = 1 << 6;
    pub const ACCESSOR_IS_EXTERNAL: u64 = 1 << 7;
    /// Accessor flag word bit 8: the accessor is declared `inline`.
    pub const ACCESSOR_IS_INLINE: u64 = 1 << 8;
    /// Both modality bits (4-5). Shared by the property word and the accessor word, which is how an
    /// accessor's default is derived from its property.
    pub const MODALITY_MASK: u64 = 0b11_0000;
    /// Only this shared declaration prefix is inherited by an absent accessor flag word.
    pub const ACCESSOR_DEFAULT_MASK: u64 = 1 | VISIBILITY_MASK | MODALITY_MASK;
    /// The schema's `isStatic` bit.
    pub const IS_STATIC: u64 = 1 << 19;
}

/// The `Type` a `vararg` parameter RECORDS: `Array<out E>`, not the invariant `Array<E>` the
/// checker carries.
///
/// A `vararg` accepts any subtype of its element, and kotlinc writes that covariance into the
/// recorded array's `Argument.projection`. A primitive specialized array (`vararg xs: Int` →
/// `IntArray`) has no type argument at all and is recorded unchanged. The element's own record stays
/// unprojected — it travels separately as `ValueParameter.vararg_element_type`.
pub fn vararg_recorded_type(ty: crate::types::Ty) -> crate::types::Ty {
    use crate::types::Ty;
    let TyKind::Obj(name, args) = ty.kind() else {
        return ty;
    };
    match args.first().copied() {
        Some(element)
            if ty.is_reference_array()
                && !matches!(
                    element.kind(),
                    TyKind::OutProjection(_) | TyKind::StarProjection(_)
                ) =>
        {
            Ty::obj_args_name(name, &[Ty::out_projection(element)])
        }
        _ => ty,
    }
}

/// Convert a source vararg element declaration into the type and spelling pair Kotlin metadata
/// records for the parameter/property. Keeping the pair together prevents an element alias from
/// being attached to the synthetic array classifier itself.
pub(crate) fn vararg_recorded_declaration(
    ty: crate::types::Ty,
    element_spelling: &crate::spelling::Spelled,
) -> (crate::types::Ty, crate::spelling::Spelled) {
    (
        vararg_recorded_type(ty),
        element_spelling.as_array_element(),
    )
}

/// Whether a signature position forces the declaration to record an explicit
/// `JvmMethodSignature.desc` because its JVM descriptor is not recoverable from the recorded Kotlin
/// type.
///
/// A reader maps a `Type`'s CLASS NAME through a flat table (`kotlin/Int` → `I`,
/// `kotlin/collections/List` → `Ljava/util/List;`, `kotlin/IntArray` → `[I`). `kotlin/Array` has no
/// entry: its descriptor depends on the type ARGUMENT (`Array<String>` → `[Ljava/lang/String;`),
/// which a name-keyed table cannot express. So kotlinc records the descriptor for any signature
/// holding one anywhere — parameter, extension receiver, or return — a `vararg` of a reference
/// element included, since that is recorded as an `Array`. Only the OUTERMOST classifier counts: an
/// array nested inside another type (`List<Array<String>>`) is erased away before the descriptor.
pub fn descriptor_needs_recording(ty: crate::types::Ty) -> bool {
    ty.non_null().is_reference_array()
}

/// Plain strings share one `Record` per run, as kotlinc's `JvmStringTable` extends its last trivial
/// record; an index in `record_starts` (a literal class id) opens a new run.
pub(crate) fn serialize_string_table_types(
    records: &[Pb],
    local_names: &[u32],
    record_starts: &[u32],
) -> Pb {
    let mut out = Pb::new();
    let mut i = 0;
    while i < records.len() {
        if !records[i].is_empty() {
            out.repeated_message(1, &records[i]);
            i += 1;
            continue;
        }

        let mut end = i + 1;
        while end < records.len()
            && records[end].is_empty()
            && !record_starts.contains(&(end as u32))
        {
            end += 1;
        }
        let mut record = Pb::new();
        if end - i > 1 {
            record.field_varint(1, (end - i) as u64);
        }
        out.repeated_message(1, &record);
        i = end;
    }
    // `StringTableTypes.localName` (packed field 5): the indices whose strings are LOCAL class
    // names — raw internal names used as class ids verbatim (kotlinc's anonymous-class encoding).
    if !local_names.is_empty() {
        let mut packed = Pb::new();
        for &index in local_names {
            packed.varint(index as u64);
        }
        out.field_bytes(5, packed.as_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::types::Ty;

    #[test]
    fn a_reference_vararg_records_an_out_projected_array() {
        let array = Ty::obj_args("kotlin/Array", &[Ty::String]);
        assert_eq!(
            vararg_recorded_type(array),
            Ty::obj_args("kotlin/Array", &[Ty::out_projection(Ty::String)])
        );
        // Idempotent: an already-projected argument is not double-wrapped.
        assert_eq!(
            vararg_recorded_type(vararg_recorded_type(array)),
            vararg_recorded_type(array)
        );
    }

    #[test]
    fn a_primitive_vararg_array_is_recorded_unchanged() {
        // `vararg xs: Int` is an `IntArray` — no type argument, so nothing to project.
        let ints = Ty::obj("kotlin/IntArray");
        assert_eq!(vararg_recorded_type(ints), ints);
    }

    #[test]
    fn only_a_reference_array_forces_a_recorded_descriptor() {
        // `kotlin/Array`'s descriptor depends on its argument, so it must be recorded — through a
        // `?` as well. Everything a name-keyed table maps needs nothing.
        assert!(descriptor_needs_recording(Ty::obj_args(
            "kotlin/Array",
            &[Ty::String]
        )));
        assert!(descriptor_needs_recording(Ty::nullable(Ty::obj_args(
            "kotlin/Array",
            &[Ty::String]
        ))));
        assert!(!descriptor_needs_recording(Ty::obj("kotlin/IntArray")));
        assert!(!descriptor_needs_recording(Ty::Int));
        assert!(!descriptor_needs_recording(Ty::obj_args(
            "kotlin/collections/List",
            &[Ty::obj_args("kotlin/Array", &[Ty::String])]
        )));
    }

    /// kotlinc's `JvmStringTable` opens a record for each literal class id and extends it with the
    /// plain strings that follow, so `["me", "()La/B;", "a/L$1", "x"]` with a local `a/L$1` at 2 is
    /// two runs of two, plus the local-name list.
    #[test]
    fn a_literal_class_id_opens_its_own_record_run() {
        let plain = Pb::new();
        let encoded = serialize_string_table_types(
            &[plain.clone(), plain.clone(), plain.clone(), plain],
            &[2],
            &[2],
        );
        assert_eq!(
            encoded.as_bytes(),
            &[0x0a, 0x02, 0x08, 0x02, 0x0a, 0x02, 0x08, 0x02, 0x2a, 0x01, 0x02]
        );
    }

    #[test]
    fn string_table_types_merge_only_plain_record_runs() {
        let plain = Pb::new();
        let mut predefined = Pb::new();
        predefined.field_varint(2, 8);
        let mut operation = Pb::new();
        operation.field_varint(3, 2);

        let encoded = serialize_string_table_types(
            &[
                plain.clone(),
                plain,
                predefined,
                operation.clone(),
                operation,
            ],
            &[],
            &[],
        );

        assert_eq!(
            encoded.as_bytes(),
            &[
                0x0a, 0x02, 0x08, 0x02, // two plain records
                0x0a, 0x02, 0x10, 0x08, // predefined index
                0x0a, 0x02, 0x18, 0x02, // operation
                0x0a, 0x02, 0x18, 0x02, // identical operation stays separate
            ]
        );
    }
}

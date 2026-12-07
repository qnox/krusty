//! Explicit backing field declarations and their owner-visible read type.

use super::*;

#[test]
fn explicit_backing_field_requires_read_only_property() {
    let errors = check_with_detected_features(
        "// LANGUAGE: +ExplicitBackingFields\n\
         class Holder {\n\
             var value: Any field: String = \"value\"\n\
         }",
    );
    assert_eq!(
        errors,
        ["an explicit backing field requires a final, read-only property with default accessors"]
    );
}

#[test]
fn explicit_backing_field_type_must_refine_property_type() {
    let errors = check_with_detected_features(
        "// LANGUAGE: +ExplicitBackingFields\n\
         class Holder {\n\
             val value: String field: Any = \"value\"\n\
         }",
    );
    assert_eq!(
        errors,
        [
            "backing field type of 'value' is 'Any', which is not a subtype of its property type 'String'."
        ]
    );
}

#[test]
fn inferred_explicit_backing_field_type_reports_one_exact_mismatch() {
    let errors = check_with_detected_features(
        "// LANGUAGE: +ExplicitBackingFields\n\
         class Holder {\n\
             val value: String field = 1\n\
         }",
    );
    assert_eq!(
        errors,
        [
            "backing field type of 'value' is 'Int', which is not a subtype of its property type 'String'."
        ]
    );
}

#[test]
fn explicit_backing_field_accepts_semantic_value_class_type() {
    let errors = check_with_annotation_fixtures(
        "// LANGUAGE: +ExplicitBackingFields\n\
         @kotlin.jvm.JvmInline value class Label(val text: String)\n\
         class Holder {\n\
             val value: Any field: Label = Label(\"value\")\n\
         }",
        true,
    )
    .0;
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn owner_reads_explicit_backing_field_at_its_narrower_type() {
    let errors = check_with_detected_features(
        "// LANGUAGE: +ExplicitBackingFields\n\
         interface Base { val value: Any }\n\
         class Holder : Base {\n\
             final override val value: Any field: String = \"OK\"\n\
             fun read(): String = accept(value)\n\
         }\n\
         fun accept(value: String): String = value\n",
    );
    assert!(errors.is_empty(), "{errors:?}");
}

/// A member inner class is not compiled into the declaring class, so it calls the getter.
/// The getter returns the public type; the read is still the field's narrower type, and a
/// member that exists only on that type — including a `var` hidden behind the public `val` —
/// is usable. kotlinc 2.4.21 accepts this.
#[test]
fn inner_class_uses_members_of_an_explicit_backing_field() {
    let errors = check_with_detected_features(
        "// LANGUAGE: +ExplicitBackingFields\n\
         interface Flow<T> { val value: T }\n\
         class MutableFlow<T>(override var value: T) : Flow<T>\n\
         interface Host { val offset: Flow<Int?> }\n\
         private class Outer : Host {\n\
             override val offset: Flow<Int?>\n\
                 field = MutableFlow<Int?>(null)\n\
             fun clear() { offset.value = null }\n\
             private inner class Listener {\n\
                 fun moved(next: Int?) { offset.value = next }\n\
             }\n\
         }\n",
    );
    assert!(errors.is_empty(), "{errors:?}");
}

/// The field type is visible in the declaring class, including a nested class. A top-level
/// extension and a receiver lambda outside that class read the public type. kotlinc 2.4.21
/// reports `length` unresolved on `Any` there.
#[test]
fn an_extension_or_outside_lambda_does_not_see_an_explicit_backing_field() {
    let errors = check_with_detected_features(
        "// LANGUAGE: +ExplicitBackingFields\n\
         class Holder {\n\
             val value: Any\n\
                 field: String = \"OK\"\n\
             fun inside(): Int = value.length\n\
             fun insideLambda(): Int {\n\
                 val block: Holder.() -> Int = { value.length }\n\
                 return block()\n\
             }\n\
             private inner class Listener {\n\
                 fun read(): Int = value.length\n\
             }\n\
         }\n\
         fun Holder.topExtension(): Int = value.length\n\
         fun outside(holder: Holder): Int {\n\
             val block: Holder.() -> Int = { value.length }\n\
             return holder.block()\n\
         }\n",
    );
    assert_eq!(
        errors,
        [
            "Unresolved reference 'length' on receiver of type 'Any'.",
            "Unresolved reference 'length' on receiver of type 'Any'.",
        ]
    );
}

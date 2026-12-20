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

fn check_explicit_backing_with_kotlin_fixtures(src: &str) -> Vec<String> {
    let mut diagnostics = DiagSink::new();
    let stdlib_stubs = "package kotlin\nannotation class PublishedApi\n";
    let collections_stubs = "package kotlin.collections\ninterface List<out E> { val size: Int }\ninterface MutableList<E> : List<E> { fun add(element: E): Boolean }\nfun <T> mutableListOf(): MutableList<T> = null!!\n";
    let sources = [stdlib_stubs, collections_stubs, src];
    let _ = crate::frontend::analyze_source_set(
        &sources,
        jvm_platform(Box::new(crate::libraries::EmptySymbolSource)),
        &mut diagnostics,
    );
    diagnostics
        .diags
        .into_iter()
        .map(|diagnostic| diagnostic.msg)
        .collect()
}

/// Pass-1 `SignatureDefaults` compacts non-default class property initializers before rechecking
/// retained default expressions. Explicit backing-field checks must skip non-default-owned
/// classes while still checking local classes declared inside retained defaults.
#[test]
fn compacted_signature_defaults_skip_non_default_explicit_backing_field_initializers() {
    let stdlib_stubs = "package kotlin.collections\ninterface List<out E> { val size: Int }\ninterface MutableList<E> : List<E> { fun add(element: E): Boolean }\nfun <T> mutableListOf(): MutableList<T> = null!!\n";
    let source = "// LANGUAGE: +ExplicitBackingFields\n\
        class Holder(val seed: String = \"seed\") {\n\
            val items: List<String>\n\
                field = mutableListOf<String>()\n\
            constructor(a: String, b: String = \"ctor\") : this(a) {\n\
                items.add(b)\n\
            }\n\
            fun record(label: String = \"default\", target: MutableList<String> = items): Int {\n\
                target.add(label)\n\
                return items.size\n\
            }\n\
        }\n\
        fun withLocalDefault(\n\
            value: String = run {\n\
                class LocalHolder {\n\
                    val backed: Any\n\
                        field: String = \"local\"\n\
                    fun read(): String = backed\n\
                }\n\
                LocalHolder().read()\n\
            },\n\
        ): String = value\n\
        fun <R> run(block: () -> R): R = block()\n";
    let (_, _, diagnostics) =
        retained_standalone_source_set_with_prepare(&[stdlib_stubs, source], |_, _| {});
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
}

#[test]
fn public_api_inline_bodies_expose_only_public_property_type() {
    let errors = check_explicit_backing_with_kotlin_fixtures(
        "// LANGUAGE: +ExplicitBackingFields\n\
         open class Holder {\n\
             val backed: Any\n\
                 field: String = \"OK\"\n\
             inline fun pubInline(): Int = backed.length\n\
             inline fun pubInlineQualified(other: Holder): Int = other.backed.length\n\
             protected inline fun protInline(): Int = backed.length\n\
             @PublishedApi internal inline fun pubApiInline(): Int = backed.length\n\
             inline fun String.memberExt(): Int = backed.length\n\
             inline fun withDefault(noinline f: () -> Int = { backed.length }): Int = f()\n\
             inline val pubVal: Int get() = backed.length\n\
         }\n",
    );
    assert_eq!(
        errors,
        [
            "Unresolved reference 'length' on receiver of type 'Any'.",
            "Unresolved reference 'length' on receiver of type 'Any'.",
            "Unresolved reference 'length' on receiver of type 'Any'.",
            "Unresolved reference 'length' on receiver of type 'Any'.",
            "Unresolved reference 'length' on receiver of type 'Any'.",
            "Unresolved reference 'length' on receiver of type 'Any'.",
            "Unresolved reference 'length' on receiver of type 'Any'.",
        ]
    );
}

#[test]
fn non_public_api_inline_bodies_see_explicit_backing_field_type() {
    let errors = check_explicit_backing_with_kotlin_fixtures(
        "// LANGUAGE: +ExplicitBackingFields\n\
         open class Holder {\n\
             val backed: Any\n\
                 field: String = \"OK\"\n\
             internal inline fun intInline(other: Holder): Int =\n\
                 backed.length + this.backed.length + other.backed.length\n\
             internal inline fun intAnon(): Int {\n\
                 val o = object {\n\
                     val x: Any\n\
                         field: String = \"OK\"\n\
                     val len: Int = x.length\n\
                     fun size(): Int = x.length + backed.length\n\
                 }\n\
                 return o.len + o.size()\n\
             }\n\
             private inline fun privInline(): Int = backed.length\n\
             internal inline val intVal: Int get() = backed.length\n\
             private inline val privVal: Int get() = backed.length\n\
         }\n\
         internal class InternalHolder {\n\
             val backed: Any\n\
                 field: String = \"OK\"\n\
             inline fun pubInInternal(): Int = backed.length\n\
         }\n\
         private class PrivHolder {\n\
             val backed: Any\n\
                 field: String = \"OK\"\n\
             inline fun pubInPriv(): Int = backed.length\n\
         }\n",
    );
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn public_api_inline_anonymous_object_hides_explicit_backing_field_type() {
    let errors = check_explicit_backing_with_kotlin_fixtures(
        "// LANGUAGE: +ExplicitBackingFields\n\
         inline fun pubAnon(): Int = object {\n\
             val x: Any\n\
                 field: String = \"OK\"\n\
             fun size(): Int = x.length\n\
         }.size()\n\
         @PublishedApi internal inline fun pubApiAnon(): Int = object {\n\
             val x: Any\n\
                 field: String = \"OK\"\n\
             fun size(): Int = x.length\n\
         }.size()\n",
    );
    assert_eq!(
        errors,
        [
            "Unresolved reference 'length' on receiver of type 'Any'.",
            "Unresolved reference 'length' on receiver of type 'Any'.",
        ]
    );
}

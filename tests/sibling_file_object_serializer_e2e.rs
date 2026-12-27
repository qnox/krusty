//! `@Serializable(with = X::class)` where `X` is an `object` another file of the module declares.
//!
//! kotlinc's generated `serializer()` returns `X.INSTANCE`. krusty read the object's kind from its
//! own file's classes only, so a sibling file's object was taken for a serializer class and built
//! with `new X(KClass)`, a constructor an object does not have.

use super::serialization_test_support::both_compilers_box_files;

#[test]
fn a_sibling_file_object_serializer_is_its_singleton() {
    let declarations = "import kotlinx.serialization.Serializable\n\
        \n\
        @Serializable(with = MarkSerializer::class)\n\
        sealed interface Mark {\n\
        \x20   data class Text(val text: String) : Mark\n\
        }\n";
    let serializer = "import kotlinx.serialization.KSerializer\n\
        import kotlinx.serialization.descriptors.PrimitiveKind\n\
        import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor\n\
        import kotlinx.serialization.descriptors.SerialDescriptor\n\
        import kotlinx.serialization.encoding.Decoder\n\
        import kotlinx.serialization.encoding.Encoder\n\
        \n\
        object MarkSerializer : KSerializer<Mark> {\n\
        \x20   override val descriptor: SerialDescriptor =\n\
        \x20       PrimitiveSerialDescriptor(\"Mark\", PrimitiveKind.STRING)\n\
        \x20   override fun serialize(encoder: Encoder, value: Mark) =\n\
        \x20       encoder.encodeString((value as Mark.Text).text)\n\
        \x20   override fun deserialize(decoder: Decoder): Mark = Mark.Text(decoder.decodeString())\n\
        }\n";
    let main = "fun box(): String =\n\
        \x20   if (Mark.serializer() === MarkSerializer) \"OK\" else \"not the singleton\"\n";
    let outcome = both_compilers_box_files(
        &[
            ("Declarations.kt", declarations),
            ("MarkSerializer.kt", serializer),
            ("Main.kt", main),
        ],
        "sibling_object_serializer",
    );
    assert_eq!(outcome, "OK");
}

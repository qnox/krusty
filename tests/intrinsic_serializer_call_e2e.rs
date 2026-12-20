//! `kotlinx.serialization.serializer<T>()` intrinsic calls resolve `T`'s serializer directly,
//! matching `kotlinc`'s serialization plugin without emitting a `SingletonValue` against the
//! `kotlinx/serialization/SerializersKt` file facade.

use super::common::{compare_with_kotlinc_plugin, kotlinc_lib_dir, method_instructions};
use super::serialization_test_support::{
    both_compilers_box, both_compilers_box_against_dependency, both_compilers_box_files,
    reference_dependency, runtime_jars,
};

const DEPENDENCY: &str = "package dep

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder

@Serializable(with = ReadingSerializer::class)
sealed class Reading {
    data class Number(val value: Int) : Reading()
    data class Text(val value: String) : Reading()
}

object ReadingSerializer : KSerializer<Reading> {
    override val descriptor: SerialDescriptor =
        PrimitiveSerialDescriptor(\"dep.Reading\", PrimitiveKind.STRING)
    override fun serialize(encoder: Encoder, value: Reading) = encoder.encodeString(
        when (value) {
            is Reading.Number -> value.value.toString()
            is Reading.Text -> value.value
        }
    )
    override fun deserialize(decoder: Decoder): Reading {
        val text = decoder.decodeString()
        return text.toIntOrNull()?.let { Reading.Number(it) } ?: Reading.Text(text)
    }
}

@Serializable
data class Entry(val id: Int)

@Serializable
object Marker

@Serializable
class GenericBox<T>(val value: T)
";

#[test]
fn external_class_and_json_element_serializer_intrinsic_matches_kotlinc() {
    let consumer = "import dep.Entry
import dep.GenericBox
import dep.Marker
import dep.Reading
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.serializer

interface SettingValueSerializer<T : Any> {
    val serializer: KSerializer<T>
}

object JsonElementSettingSerializerDescriptor : SettingValueSerializer<JsonElement> {
    override val serializer: KSerializer<JsonElement> = serializer()
}

inline fun <reified T> reifiedSer(): KSerializer<T> = serializer()

fun box(): String {
    val results = listOf(
        JsonElementSettingSerializerDescriptor.serializer.descriptor.serialName,
        serializer<JsonElement?>().descriptor.serialName,
        serializer<List<JsonElement>>().descriptor.serialName,
        serializer<Reading>().descriptor.serialName,
        serializer<Reading?>().descriptor.serialName,
        serializer<List<Reading>>().descriptor.serialName,
        serializer<Entry>().descriptor.serialName,
        serializer<Marker>().descriptor.serialName,
        serializer<GenericBox<Int>>().descriptor.serialName,
        serializer<Int>().descriptor.serialName,
        serializer<Int?>().descriptor.serialName,
        serializer<List<Int>>().descriptor.serialName,
        reifiedSer<Reading>().descriptor.serialName,
        reifiedSer<JsonElement>().descriptor.serialName,
    )
    return results.joinToString(\"|\")
}
";
    let outcome = both_compilers_box_against_dependency(
        DEPENDENCY,
        consumer,
        "external_intrinsic_serializer",
    );
    assert_eq!(
        outcome,
        "kotlinx.serialization.json.JsonElement|kotlinx.serialization.json.JsonElement?|kotlin.collections.ArrayList|dep.Reading|dep.Reading?|kotlin.collections.ArrayList|dep.Entry|dep.Marker|dep.GenericBox|kotlin.Int|kotlin.Int?|kotlin.collections.ArrayList|dep.Reading|kotlinx.serialization.json.JsonElement"
    );
}

fn clinit_call_rows(disassembly: &str) -> Vec<String> {
    method_instructions(disassembly, "static {};")
        .into_iter()
        .filter_map(|row| row.split_once(": ").map(|(_, code)| code.to_string()))
        .filter(|code| {
            [
                "getstatic",
                "invokevirtual",
                "invokespecial",
                "invokestatic",
                "invokeinterface",
                "new",
            ]
            .iter()
            .any(|opcode| code.starts_with(opcode))
        })
        .collect()
}

#[test]
fn external_intrinsic_serializer_bytecode_matches_kotlinc() {
    let plugin = kotlinc_lib_dir()
        .expect("the reference compiler must be provisioned")
        .join("kotlinx-serialization-compiler-plugin.jar");
    let extra = vec![format!("-Xplugin={}", plugin.display())];
    let mut classpath = vec![reference_dependency(
        DEPENDENCY,
        "external_intrinsic_serializer_bytes",
    )];
    classpath.extend(runtime_jars());
    let src = "import dep.Reading
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.serializer

object Descriptor {
    val json: KSerializer<JsonElement> = serializer()
    val jsonNullable: KSerializer<JsonElement?> = serializer()
    val reading: KSerializer<Reading> = serializer()
    val listJson: KSerializer<List<JsonElement>> = serializer()
    val number: KSerializer<Int> = serializer()
}
";
    let built = compare_with_kotlinc_plugin(
        "ExternalIntrinsicSerializerBytes",
        src,
        "Descriptor",
        &classpath,
        "25",
        &extra,
    )
    .expect("the reference compiler and javap must be available to this regression");
    let want = clinit_call_rows(&built.reference);
    let got = clinit_call_rows(&built.krusty);
    assert!(
        want.iter()
            .any(|row| row.contains("JsonElement$Companion.serializer"))
            && want
                .iter()
                .any(|row| row.contains("dep/Reading$Companion.serializer"))
            && !want
                .iter()
                .any(|row| row.contains("kotlinx/serialization/SerializersKt")),
        "kotlinc contract: calls companion accessors rather than kotlinx/serialization/SerializersKt (want={want:#?}):\n{}",
        built.reference
    );
    assert_eq!(
        got, want,
        "intrinsic serializer static initializer instructions (got={got:#?}):\n{}",
        built.krusty
    );
}

#[test]
fn same_file_and_sibling_file_intrinsic_serializer_matches_kotlinc() {
    let declarations = "import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.serializer

@Serializable
class SiblingPlain(val x: Int)

@Serializable
object SiblingObj

@Serializable
class SiblingGeneric<T>(val value: T)

@Serializable(with = SiblingCustomSerializer::class)
class SiblingCustom(val label: String)

object SiblingCustomSerializer : KSerializer<SiblingCustom> {
    override val descriptor = PrimitiveSerialDescriptor(\"SiblingCustom\", PrimitiveKind.STRING)
    override fun serialize(encoder: Encoder, value: SiblingCustom) = encoder.encodeString(value.label)
    override fun deserialize(decoder: Decoder) = SiblingCustom(decoder.decodeString())
}

@Serializable
sealed class SiblingSealed {
    @Serializable
    data class Leaf(val n: Int) : SiblingSealed()
}

fun siblingIntrinsicNames(): String = listOf(
    serializer<SiblingPlain>().descriptor.serialName,
    serializer<SiblingObj>().descriptor.serialName,
    serializer<SiblingGeneric<String>>().descriptor.serialName,
    serializer<SiblingCustom>().descriptor.serialName,
    serializer<SiblingSealed>().descriptor.serialName,
).joinToString(\",\")
";
    let main = "import kotlinx.serialization.Serializable
import kotlinx.serialization.serializer

@Serializable
class MainPlain(val y: Int)

@Serializable
class MainGeneric<T>(val inner: T)

fun box(): String {
    val sibling = siblingIntrinsicNames()
    val local = listOf(
        serializer<SiblingPlain>().descriptor.serialName,
        serializer<SiblingObj>().descriptor.serialName,
        serializer<SiblingGeneric<Int>>().descriptor.serialName,
        serializer<SiblingCustom>().descriptor.serialName,
        serializer<SiblingSealed>().descriptor.serialName,
        serializer<MainPlain>().descriptor.serialName,
        serializer<MainGeneric<String>>().descriptor.serialName,
    ).joinToString(\",\")
    return \"$sibling|$local\"
}
";
    let outcome = both_compilers_box_files(
        &[("Declarations.kt", declarations), ("Main.kt", main)],
        "sibling_intrinsic_serializer",
    );
    assert_eq!(
        outcome,
        "SiblingPlain,SiblingObj,SiblingGeneric,SiblingCustom,SiblingSealed|SiblingPlain,SiblingObj,SiblingGeneric,SiblingCustom,SiblingSealed,MainPlain,MainGeneric"
    );
}

#[test]
fn serializers_module_extension_serializer_is_not_hijacked() {
    let src = "import kotlinx.serialization.KSerializer
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.SerializersModule
import kotlinx.serialization.serializer

class Token(val raw: String)

object TokenSerializer : KSerializer<Token> {
    override val descriptor = PrimitiveSerialDescriptor(\"Token\", PrimitiveKind.STRING)
    override fun serialize(encoder: Encoder, value: Token) = encoder.encodeString(value.raw)
    override fun deserialize(decoder: Decoder) = Token(decoder.decodeString())
}

fun box(): String {
    val module = SerializersModule {
        contextual(Token::class, TokenSerializer)
    }
    return module.serializer<Token>().descriptor.serialName
}
";
    let outcome = both_compilers_box(src, "serializers_module_serializer_extension");
    assert_eq!(outcome, "Token");
}

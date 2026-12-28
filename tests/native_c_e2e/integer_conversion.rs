use super::common::{expect_native_box, kotlin_native_box};

// PLATFORM-SPECIFIC: Kotlin/Native supplies the kotlinx.cinterop integer conversion declarations.
#[test]
fn native_c_integer_conversions_follow_c_width_and_signedness() {
    let source = r#"
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.convert

@OptIn(ExperimentalForeignApi::class)
fun box(): String {
    val signedByte: Byte = -1
    val signedShort: Short = -2
    val signedInt = -3
    val signedLong = 0x100000004L
    val unsignedByte: UByte = 0xFFu
    val unsignedShort: UShort = 0xFFFEu
    val unsignedInt = 0xFFFFFFFDu
    val unsignedLong = 0x100000004uL
    if (signedByte.convert<ULong>() != ULong.MAX_VALUE) return "signed byte widening"
    if (signedShort.convert<UInt>() != UInt.MAX_VALUE - 1u) return "signed short widening"
    if (signedInt.convert<Long>() != -3L) return "signed int widening"
    if (signedLong.convert<Int>() != 4) return "signed long narrowing"
    if (unsignedByte.convert<Int>() != 255) return "unsigned byte widening"
    if (unsignedShort.convert<UInt>() != 65534u) return "unsigned short widening"
    if (unsignedInt.convert<Long>() != 4294967293L) return "unsigned int widening"
    if (unsignedLong.convert<UByte>() != 4u.toUByte()) return "unsigned long narrowing"
    return "OK"
}
"#;
    if let Some(answer) = kotlin_native_box(source) {
        assert_eq!(answer, "OK");
    }
    expect_native_box(source, "NativeCIntegerConversion", "OK");
}

// PLATFORM-SPECIFIC: Kotlin/Native supplies the kotlinx.cinterop native heap declarations.
#[test]
fn a_source_allocation_on_the_native_heap_interprets_an_opaque_pointed_object() {
    let source = r#"
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.nativeHeap
import kotlinx.cinterop.alloc
import kotlinx.cinterop.free

@OptIn(ExperimentalForeignApi::class)
fun box(): String {
    val block = nativeHeap.alloc(8L, 8)
    nativeHeap.free(block)
    return "OK"
}
"#;
    if let Some(answer) = kotlin_native_box(source) {
        assert_eq!(answer, "OK");
    }
    expect_native_box(source, "NativeHeapOpaquePointed", "OK");
}

// PLATFORM-SPECIFIC: Kotlin/Native supplies the kotlinx.cinterop stable reference declarations.
#[test]
fn a_stable_reference_survives_a_round_trip_through_an_opaque_pointer() {
    let source = r#"
import kotlinx.cinterop.COpaquePointer
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.StableRef
import kotlinx.cinterop.asStableRef

@OptIn(ExperimentalForeignApi::class)
fun box(): String {
    val reference = StableRef.create("kept")
    val opaque: COpaquePointer = reference.asCPointer()
    val back = opaque.asStableRef<String>()
    if (back.get() != "kept") return "the reference lost its value"
    if (reference.asCPointer() != opaque) return "the reference changed its address"
    back.dispose()
    return "OK"
}
"#;
    if let Some(answer) = kotlin_native_box(source) {
        assert_eq!(answer, "OK");
    }
    expect_native_box(source, "NativeStableReferenceRoundTrip", "OK");
}

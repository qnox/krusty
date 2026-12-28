//! Programs that call the C library and run in a dynamic image, compared with what
//! kotlinc-native builds from the same source.

use std::process::Command;

use super::common;
use super::dependency_bodies::{
    compile_consumer_with_imports, host, official_program_output, require, stdlib,
};
use super::interop::Scratch;
use krusty::klib_libraries::KlibLibraryInput;

/// A string converted by the C library's `iconv`, which only a dynamic image can call.
const ICONV_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.iconv.*
import platform.posix.malloc

fun cString(vararg codes: Int): CPointer<ByteVar> {
    val p = malloc((codes.size + 1).toULong())!!.reinterpret<ByteVar>()
    for (i in codes.indices) p[i] = codes[i].toByte()
    p[codes.size] = 0
    return p
}

fun box(): String {
    val cd = iconv_open(cString(0x49, 0x53, 0x4f, 0x2d, 0x38, 0x38, 0x35, 0x39, 0x2d, 0x31), cString(0x55, 0x54, 0x46, 0x2d, 0x38))
    if (cd == null || cd.toLong() == -1L) return \"iconv_open failed\"
    val input = cString(0x63, 0x61, 0x66, 0xc3, 0xa9)
    val out = malloc(16u)!!.reinterpret<ByteVar>()
    val inLeft = malloc(8u)!!.reinterpret<LongVar>()
    inLeft.pointed.value = 5
    val outLeft = malloc(8u)!!.reinterpret<LongVar>()
    outLeft.pointed.value = 16
    val inCell = malloc(8u)!!.reinterpret<LongVar>()
    inCell.pointed.value = input.toLong()
    val outCell = malloc(8u)!!.reinterpret<LongVar>()
    outCell.pointed.value = out.toLong()
    val rc = iconv(cd, inCell.reinterpret<CPointerVar<ByteVar>>(), inLeft.reinterpret<ULongVar>(), outCell.reinterpret<CPointerVar<ByteVar>>(), outLeft.reinterpret<ULongVar>())
    var text = \"rc=\" + rc + \" bytes=\"
    for (i in 0 until (16 - outLeft.pointed.value).toInt()) text += (out[i].toInt() and 0xff).toString() + \",\"
    return text
}
";

/// `PT_INTERP`, the program header that names a dynamic image's loader.
fn names_a_loader(image: &[u8]) -> bool {
    let half = |at: usize| u16::from_le_bytes([image[at], image[at + 1]]) as usize;
    let offset = u64::from_le_bytes(image[0x20..0x28].try_into().expect("e_phoff")) as usize;
    let (size, count) = (half(0x36), half(0x38));
    (0..count).any(|index| {
        let at = offset + index * size;
        u32::from_le_bytes(image[at..at + 4].try_into().expect("p_type")) == 3
    })
}

// PLATFORM-SPECIFIC: `platform.iconv` is a Kotlin/Native platform library, and the C library is
// imported only by the Native linker.
#[test]
fn a_program_calling_iconv_links_the_c_library_and_prints_what_kotlinc_native_prints() {
    dynamic_program_prints_what_kotlinc_native_prints(ICONV_SOURCE, "rc=0 bytes=99,97,102,233,\n");
}

/// `iconv` rejecting a byte no UTF-8 sequence starts with reports it through `errno`, which the C
/// library and the program's own `platform.posix.errno` must read as one value.
const ICONV_ERRNO_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.*
import platform.iconv.*
import platform.posix.errno
import platform.posix.malloc

fun cString(vararg codes: Int): CPointer<ByteVar> {
    val p = malloc((codes.size + 1).toULong())!!.reinterpret<ByteVar>()
    for (i in codes.indices) p[i] = codes[i].toByte()
    p[codes.size] = 0
    return p
}

fun box(): String {
    val cd = iconv_open(cString(0x49, 0x53, 0x4f, 0x2d, 0x38, 0x38, 0x35, 0x39, 0x2d, 0x31), cString(0x55, 0x54, 0x46, 0x2d, 0x38))
    if (cd == null || cd.toLong() == -1L) return \"iconv_open failed\"
    val input = cString(0x61, 0xff, 0x62)
    val out = malloc(16u)!!.reinterpret<ByteVar>()
    val inLeft = malloc(8u)!!.reinterpret<LongVar>()
    inLeft.pointed.value = 3
    val outLeft = malloc(8u)!!.reinterpret<LongVar>()
    outLeft.pointed.value = 16
    val inCell = malloc(8u)!!.reinterpret<LongVar>()
    inCell.pointed.value = input.toLong()
    val outCell = malloc(8u)!!.reinterpret<LongVar>()
    outCell.pointed.value = out.toLong()
    val rc = iconv(cd, inCell.reinterpret<CPointerVar<ByteVar>>(), inLeft.reinterpret<ULongVar>(), outCell.reinterpret<CPointerVar<ByteVar>>(), outLeft.reinterpret<ULongVar>())
    return \"rc=\" + rc + \" errno=\" + errno + \" left=\" + inLeft.pointed.value
}
";

#[test]
fn a_failing_iconv_call_sets_the_errno_the_program_reads() {
    dynamic_program_prints_what_kotlinc_native_prints(
        ICONV_ERRNO_SOURCE,
        "rc=18446744073709551615 errno=84 left=2\n",
    );
}

/// A platform library's declarations carry no `@ExperimentalForeignApi` (the distribution makes
/// them with `-Xdisable-experimental-annotation`), so a call that takes no pointer needs no
/// opt-in under either compiler.
const PLATFORM_CALLS_WITHOUT_OPT_IN_SOURCE: &str = "\
import platform.posix.abs
import platform.posix.sched_yield

fun box(): String = \"yield=\" + sched_yield() + \" abs=\" + abs(-5)
";

// PLATFORM-SPECIFIC: `platform.posix` is a Kotlin/Native platform library.
#[test]
fn a_platform_call_taking_no_pointer_needs_no_opt_in_as_under_kotlinc_native() {
    dynamic_program_prints_what_kotlinc_native_prints(
        PLATFORM_CALLS_WITHOUT_OPT_IN_SOURCE,
        "yield=0 abs=5\n",
    );
}

fn dynamic_program_prints_what_kotlinc_native_prints(source: &str, official: &str) {
    let Some(target) = host() else { return };
    let Some(stdlib) = stdlib() else {
        return require("the Native stdlib KLIB");
    };
    let Some(root) = crate::reference_recording_support::kotlin_native_root() else {
        return require("the Kotlin/Native distribution");
    };
    let scratch = Scratch::new();
    let oracle = scratch.0.join("oracle");
    std::fs::create_dir_all(&oracle).expect("create the oracle directory");
    let expected = official_program_output(&oracle, "", source);
    assert_eq!(expected, official, "kotlinc-native's answer");
    let stock = |name: &str| {
        KlibLibraryInput::dependency(
            root.join("klib/platform/linux_x64")
                .join(format!("org.jetbrains.kotlin.native.platform.{name}")),
        )
    };
    let platform = krusty_native::PlatformLibraries::prebuilt(
        krusty::kotlin_version::environment_release(),
        target,
    )
    .expect("the made platform libraries");
    let (objects, imports) = compile_consumer_with_imports(
        target,
        &[stdlib, stock("posix"), stock("iconv")],
        source,
        &platform,
    )
    .unwrap_or_else(|diagnostics| panic!("{diagnostics}"));
    let objects = objects.iter().map(Vec::as_slice).collect::<Vec<_>>();
    let image = krusty_native::link_program_with_libraries(&objects, &imports, target)
        .expect("link the Native program");
    assert!(
        names_a_loader(&image),
        "a program calling `iconv` is dynamic"
    );
    let executable = scratch.0.join("program");
    std::fs::write(&executable, image).expect("write the Native program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
            .expect("make the Native program executable");
    }
    let output = common::run_freshly_written(Command::new(&executable).env_clear())
        .expect("run the Native program");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout).expect("UTF-8 output"),
        format!(
            "{}{}",
            krusty_native::BOX_RESULT_FRAME,
            expected.trim_end_matches('\n')
        ),
        "the C library's `iconv` answers as it does in the program kotlinc-native builds"
    );
}

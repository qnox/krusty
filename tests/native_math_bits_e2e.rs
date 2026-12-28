//! `kotlin.math.abs`, the floating-point bit conversions, and iterating a `StringBuilder`.
//!
//! Each is exact and each has one detail that a naive realization gets wrong:
//!
//! - `abs` on an integral type WRAPS at the minimum, because there is no positive value to answer
//!   with. On a floating one it clears the SIGN BIT rather than negating: `-0.0 < 0.0` is false, so
//!   `if (x < 0) -x else x` hands back the negative zero it was given.
//! - `toBits` collapses every NaN to the canonical one where `toRawBits` does not — the same
//!   collapse `equals` and `hashCode` make.
//! - A BUILDER is walkable text, and the chars iterator re-reads its length every step. That is
//!   what lets a loop which shortens the builder stop where Kotlin's stops.
//!
//! Every expectation is kotlinc's, taken by running the same program under it. Portable
//! Native/Wasm coverage belongs to the shared real-KLIB conformance inventory.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

/// `abs` at each width, with the minimum and the negative zero that separate the two rules.
#[test]
fn abs_wraps_at_the_integral_minimum_and_clears_the_floating_sign() {
    let source = "import kotlin.math.abs\n\
         fun box(): String {\n\
         \x20   if (abs(-3) != 3 || abs(3) != 3 || abs(0) != 0) return \"fail int\"\n\
         \x20   // No positive value to answer with, so Kotlin answers the minimum itself.\n\
         \x20   if (abs(Int.MIN_VALUE) != Int.MIN_VALUE) return \"fail int wrap\"\n\
         \x20   if (abs(Long.MIN_VALUE) != Long.MIN_VALUE) return \"fail long wrap\"\n\
         \x20   if (abs(-3L) != 3L) return \"fail long\"\n\
         \x20   if (abs(-3.5) != 3.5 || abs(-3.5f) != 3.5f) return \"fail floating\"\n\
         \x20   // `-0.0 == 0.0`, so the sign has to be read from the BITS to see the difference.\n\
         \x20   if (1.0 / abs(-0.0) != Double.POSITIVE_INFINITY) return \"fail minus zero\"\n\
         \x20   if (1.0f / abs(-0.0f) != Float.POSITIVE_INFINITY) return \"fail minus zero float\"\n\
         \x20   if (!abs(Double.NaN).isNaN()) return \"fail nan\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "MathAbs");
    expect_native_box(source, "MathAbs", "OK");
}

/// PLATFORM-SPECIFIC: what the JVM and krusty Native answer and another reference compiler does not,
/// so the shared regression `mathLogarithmsAndHyperbolics.kt` cannot pin it.
///
/// - The cube root of a whole cube is exact. kotlinc-native answers `cbrt` from the libm of the
///   system it runs on, and glibc 2.39 answers 3.0000000000000004 for 27.0.
/// - `log2(0.3)` and `acosh(3.0)` differ in the last digit on kotlinc-wasm.
#[test]
fn whole_cube_roots_are_exact_and_log2_and_acosh_match_the_jvm() {
    let source = "import kotlin.math.acosh\n\
         import kotlin.math.cbrt\n\
         import kotlin.math.log2\n\
         fun box(): String {\n\
         \x20   for (n in 1..1000) {\n\
         \x20       val cube = n * n * n\n\
         \x20       if (cbrt(cube.toDouble()) != n.toDouble()) return \"fail cbrt $cube\"\n\
         \x20       if (cbrt(-cube.toDouble()) != -n.toDouble()) return \"fail cbrt -$cube\"\n\
         \x20       if (n <= 256 && cbrt(cube.toFloat()) != n.toFloat()) return \"fail cbrt ${cube}f\"\n\
         \x20   }\n\
         \x20   if (log2(0.3).toRawBits() != -0x4004356390ac7685L) return \"fail log2\"\n\
         \x20   if (acosh(3.0).toRawBits() != 0x3ffc34366179d427L) return \"fail acosh\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "MathExactRoots");
    expect_native_box(source, "MathExactRoots", "OK");
}

/// The bits of a floating-point value, with the one respect `toBits` and `toRawBits` differ in.
/// The shared multimodule conformance inventory exercises both directions against each selected
/// target's real stdlib artifact. This focused source-language cross-check remains JVM-only so it
/// cannot accidentally validate Native against a JVM jar.
#[test]
fn the_bit_conversions_round_trip_and_to_bits_canonicalizes_nan() {
    let source = "fun box(): String {\n\
         \x20   if (1.0f.toRawBits() != 1065353216) return \"fail float raw\"\n\
         \x20   if (1.0.toRawBits() != 4607182418800017408L) return \"fail double raw\"\n\
         \x20   // The sign bit is the whole of what tells the two zeroes apart.\n\
         \x20   if ((-0.0).toRawBits() != Long.MIN_VALUE) return \"fail minus zero\"\n\
         \x20   if (0.0.toRawBits() != 0L) return \"fail zero\"\n\
         \x20   // `toBits` answers ONE NaN whatever NaN it was given; `toRawBits` does not.\n\
         \x20   if (Double.NaN.toBits() != 9221120237041090560L) return \"fail nan canonical\"\n\
         \x20   if (Float.NaN.toBits() != 2143289344) return \"fail nan canonical float\"\n\
         \x20   if (1.5.toRawBits() != 4609434218613702656L) return \"fail one and a half\"\n\
         \x20   if (Float.fromBits(1065353216) != 1.0f) return \"fail float from bits\"\n\
         \x20   if (Double.fromBits(4607182418800017408L) != 1.0) return \"fail double from bits\"\n\
         \x20   if (1.0f.toRawBits().let(Float::fromBits) != 1.0f) return \"fail float reference\"\n\
         \x20   if (1.0.toRawBits().let(Double::fromBits) != 1.0) return \"fail double reference\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "FloatingBits");
}

/// `assertSame` is IDENTITY where `assertEquals` is equality.
///
/// Native only: `kotlin.test` is not on the cross-check's classpath, which is why every other
/// assertion test here is written the same way. The wording of the failure was read off the
/// REFERENCE toolchain rather than guessed — `Expected <a>, actual <b> is not same.`
#[test]
fn the_identity_assertions_pass_on_the_same_object_only() {
    let source = "import kotlin.test.assertSame\n\
         import kotlin.test.assertNotSame\n\
         fun box(): String {\n\
         \x20   val held = \"x\"\n\
         \x20   assertSame(held, held)\n\
         \x20   assertSame(held, held, \"with a message\")\n\
         \x20   // Equal and NOT the same object, which is the whole of the difference.\n\
         \x20   val built = StringBuilder(\"x\").toString()\n\
         \x20   if (built != held) return \"fail equal\"\n\
         \x20   assertNotSame(held, built)\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_native_box(source, "AssertSame", "OK");
}

/// A builder is walkable text, and the walk re-reads its length every step.
#[test]
fn a_string_builder_is_iterated_as_the_text_it_holds() {
    let source = "fun box(): String {\n\
         \x20   var seen = \"\"\n\
         \x20   for (c in StringBuilder(\"OK\")) seen += c\n\
         \x20   if (seen != \"OK\") return \"fail walk\"\n\
         \x20   var indexed = \"\"\n\
         \x20   for ((index, c) in StringBuilder(\"ab\").withIndex()) indexed += \"\" + index + c\n\
         \x20   if (indexed != \"0a1b\") return \"fail withIndex \" + indexed\n\
         \x20   // A `CharSequence` holding a builder walks the same way.\n\
         \x20   val text: CharSequence = StringBuilder(\"xy\")\n\
         \x20   var through = \"\"\n\
         \x20   for (c in text) through += c\n\
         \x20   if (through != \"xy\") return \"fail charsequence\"\n\
         \x20   // The bound is re-read each step, so shortening the builder stops the loop.\n\
         \x20   val shrinking = StringBuilder(\"abcd\")\n\
         \x20   var visited = \"\"\n\
         \x20   for (c in shrinking) {\n\
         \x20       visited += c\n\
         \x20       shrinking.setLength(0)\n\
         \x20   }\n\
         \x20   if (visited != \"a\") return \"fail shrinking \" + visited\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "BuilderWalk");
    expect_native_box(source, "BuilderWalk", "OK");
}

/// `setLength` counts UTF-16 units: shorter truncates, longer pads with NUL.
#[test]
fn setting_a_builders_length_truncates_or_pads_with_nul() {
    let source = "fun box(): String {\n\
         \x20   val b = StringBuilder(\"abcd\")\n\
         \x20   b.setLength(2)\n\
         \x20   if (b.toString() != \"ab\") return \"fail truncate\"\n\
         \x20   b.setLength(0)\n\
         \x20   if (b.length != 0 || b.toString() != \"\") return \"fail empty\"\n\
         \x20   b.append(\"xy\")\n\
         \x20   b.setLength(4)\n\
         \x20   if (b.length != 4) return \"fail pad length\"\n\
         \x20   if (b[2] != '\\u0000' || b[3] != '\\u0000') return \"fail pad content\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "BuilderSetLength");
    expect_native_box(source, "BuilderSetLength", "OK");
}

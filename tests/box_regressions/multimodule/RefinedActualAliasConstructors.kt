// LANGUAGE: +ExpectRefinement
// WITH_STDLIB
// MODULE: common
expect class Foo()

fun fromCommon(): Foo = Foo()

// MODULE: intermediate1()()(common)
@OptIn(ExperimentalMultiplatform::class)
@kotlin.experimental.ExpectRefinement
expect class Foo()

fun fromIntermediate(): Foo = Foo()

// MODULE: intermediate2()()(intermediate1)
@OptIn(ExperimentalMultiplatform::class)
@kotlin.experimental.ExpectRefinement
expect class Foo()

fun fromRefinement(): Foo = Foo()

// MODULE: main()()(intermediate2)
actual typealias Foo = Bar
class Bar


fun box(): String {
    val realized: Foo = Foo()
    if (realized !is Bar) return "platform constructor"
    if (fromCommon() !is Bar) return "common constructor"
    if (fromIntermediate() !is Bar) return "intermediate constructor"
    if (fromRefinement() !is Bar) return "refined constructor"
    return "OK"
}

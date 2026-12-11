// LANGUAGE: +MultiPlatformProjects, +ContextParameters
// A context property declared in an `expect class` is implicitly expect, so it has no accessor
// storage to validate; the `actual` class supplies the getter.

// MODULE: common
expect class Holder() {
    context(value: String)
    val text: String
}

fun read(holder: Holder) = with("O") { holder.text }

// MODULE: platform()()(common)
actual class Holder actual constructor() {
    context(value: String)
    actual val text: String get() = value
}

fun box() = read(Holder()) + with("K") { Holder().text }

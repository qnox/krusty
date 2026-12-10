// LANGUAGE: +MultiPlatformProjects, +ContextParameters
// An `expect` property with a context parameter has no accessor storage to validate: its
// `actual` supplies the getter.

// MODULE: common
context(value: String)
expect val text: String

fun read() = with("O") { text }

// MODULE: platform()()(common)
context(value: String)
actual val text: String get() = value

fun box() = read() + with("K") { text }

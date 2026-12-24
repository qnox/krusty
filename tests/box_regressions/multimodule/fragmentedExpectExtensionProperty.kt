// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: Common.kt
package extensionproperty

expect val Char.tag: String
fun commonValue(): String = 'O'.tag

// MODULE: platform()()(common)
// FILE: Platform.kt
package extensionproperty

actual val Char.tag: String get() = toString()
fun box(): String = commonValue() + 'K'.tag

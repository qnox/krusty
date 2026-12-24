// KOTLINC_VERSION: [2.5.0,)
// kotlinc before 2.5 fails in IR lowering on a call to a dependency's companion extension, so it
// cannot be the oracle (see companionExtensionsFromDependency.kt).
// LANGUAGE: +CompanionBlocks +CompanionExtensions

// MODULE: lib
// FILE: Library.kt
@file:OptIn(ExperimentalVersionOverloading::class)

package library

class Owner(val prefix: String)

companion fun Owner.companionExtensionFun(
    number: Int,
    @IntroducedAt("1") extraSuffix: String = "Extension",
): String = "CompanionExtension" + number + extraSuffix

// MODULE: main(lib)
// FILE: Main.kt
import library.Owner
import library.companionExtensionFun

fun box(): String {
    val extension = Owner.companionExtensionFun(2)
    if (extension != "CompanionExtension2Extension") return "extension $extension"
    if (Owner.companionExtensionFun(4, "?") != "CompanionExtension4?") return "extension explicit"
    return "OK"
}

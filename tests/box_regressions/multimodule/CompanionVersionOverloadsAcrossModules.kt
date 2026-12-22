// LANGUAGE: +CompanionBlocks +CompanionExtensions

// MODULE: lib
// FILE: Library.kt
@file:OptIn(ExperimentalVersionOverloading::class)

package library

class Owner(
    val prefix: String,
    @IntroducedAt("1") val suffix: String = "Suffix",
) {
    companion {
        fun companionBlockFun(
            number: Int,
            @IntroducedAt("1") extraSuffix: String = "Block",
        ): String = "CompanionBlock" + number + extraSuffix
    }
}

companion fun Owner.companionExtensionFun(
    number: Int,
    @IntroducedAt("1") extraSuffix: String = "Extension",
): String = "CompanionExtension" + number + extraSuffix

// MODULE: main(lib)
// FILE: Main.kt
import library.Owner
import library.companionExtensionFun

fun box(): String {
    val block = Owner.companionBlockFun(1)
    if (block != "CompanionBlock1Block") return "block $block"
    val extension = Owner.companionExtensionFun(2)
    if (extension != "CompanionExtension2Extension") return "extension $extension"
    if (Owner.companionBlockFun(3, "!") != "CompanionBlock3!") return "block explicit"
    if (Owner.companionExtensionFun(4, "?") != "CompanionExtension4?") return "extension explicit"
    return "OK"
}

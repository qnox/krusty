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

// MODULE: main(lib)
// FILE: Main.kt
import library.Owner

fun box(): String {
    val block = Owner.companionBlockFun(1)
    if (block != "CompanionBlock1Block") return "block $block"
    if (Owner.companionBlockFun(3, "!") != "CompanionBlock3!") return "block explicit"
    return "OK"
}

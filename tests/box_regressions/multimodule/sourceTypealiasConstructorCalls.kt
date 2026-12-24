// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: Common.kt
package aliases

expect open class PublicName(text: String)

class Explicit : PublicName {
    constructor(text: String) : super(text)
    constructor() : this("secondary")
}

fun exercise(): String {
    val factory: (String) -> PublicName = ::PublicName
    if (PublicName("direct").toString() != "direct") return "direct"
    if (factory("reference").toString() != "reference") return "reference"
    if (Explicit("super").toString() != "super") return "super"
    if (Explicit().toString() != "secondary") return "this"
    return "OK"
}

// MODULE: platform()()(common)
// FILE: Platform.kt
package aliases

open class Implementation(private val text: String) {
    override fun toString(): String = text
}

actual typealias PublicName = Implementation

fun box(): String = exercise()

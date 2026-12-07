// LANGUAGE: +MultiPlatformProjects
// An actual typealias realizes the constructor a common call, reference, or subclass selected.

// MODULE: common
expect open class PublicName(value: String = "OK") {
    val value: String
}

class ViaSuper(value: String) : PublicName(value)
class DefaultedChild : PublicName()

class ViaThis : PublicName {
    constructor(value: String) : super(value)
    constructor() : this("OK")
}

fun construct(): String {
    val reference: (String) -> PublicName = ::PublicName
    if (PublicName("direct").value != "direct") return "direct"
    if (reference("reference").value != "reference") return "reference"
    if (ViaSuper("super").value != "super") return "super"
    if (DefaultedChild().value != "OK") return "default super"
    return ViaThis().value
}

// MODULE: platform()()(common)
open class Implementation(val value: String)
actual typealias PublicName = Implementation

fun box(): String = construct()

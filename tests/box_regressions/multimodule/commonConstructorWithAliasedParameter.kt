// LANGUAGE: +MultiPlatformProjects

// MODULE: dependency
class PlatformData(val text: String)
open class PlatformParent(val data: PlatformData)

// MODULE: lib-common(dependency)
expect class Data
open expect class Parent(data: Data)
class Child(data: Data) : Parent(data)

// MODULE: lib(dependency)()(lib-common)
actual typealias Data = PlatformData
actual typealias Parent = PlatformParent

// MODULE: main(lib, dependency)
fun box(): String = Child(PlatformData("OK")).data.text

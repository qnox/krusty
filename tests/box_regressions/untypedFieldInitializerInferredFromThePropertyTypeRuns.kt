class Failure(val message: String)
val failures: List<Failure> field = mutableListOf()
fun record(message: String) { failures.add(Failure(message)) }
class Checks {
val failed: List<Failure> field = emptyList()
fun count() = failed.size
}
open class Parent {
open val failed: List<Any> = emptyList()
}
class Child : Parent() {
final override val failed: List<Failure> field = mutableListOf()
fun record(message: String) { failed.add(Failure(message)) }
fun message() = failed.single().message
}
fun box(): String {
record("OK")
val child = Child()
child.record("Child")
return if (Checks().count() == 0 && child.message() == "Child") {
failures.single().message
} else "Fail"
}

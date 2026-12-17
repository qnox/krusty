// A member extension that infers `Unit`, which no table records as an answer.
// 
// The marker has to settle, and member extensions keep their own signature table: one the settle
// pass did not visit. The marker reached the emitted descriptor of a real method.

class Holder {
  operator fun String.invoke() = Unit
  fun run(): String { "x"(); return "OK" }
}
fun box(): String = Holder().run()

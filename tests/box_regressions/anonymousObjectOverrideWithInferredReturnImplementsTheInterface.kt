// An anonymous object's override with an EXPRESSION body: its return type is inferred, and the
// override only overrides when the descriptor matches the interface's.
// 
// `resumeWith` returns `Unit` here, so the method must be `(Ljava/lang/Object;)V`. Published as an
// undetermined answer it became `(Ljava/lang/Object;)Ljava/lang/Object;` — a different method, so
// the class verified, loaded, and threw `AbstractMethodError` at the first call.

interface Sink {
  fun accept(value: Any?)
}
fun drive(sink: Sink): String { sink.accept("x"); return "OK" }
fun box(): String = drive(object : Sink {
  override fun accept(value: Any?) = check(value != null)
})

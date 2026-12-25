// A member EXTENSION and a plain member sharing a spelling, one of them with a DECLARED return.
// 
// Publishing an inferred return by spelling wrote it onto whichever overload the extension table
// happened to hold first — replacing a declared `Int` with a `String` and leaving the declaration
// that was actually asked about undetermined. Two wrong descriptors from one publish.

class Holder {
  fun String.z(): Int = length
  fun z() = "OK"
  fun use(): Int = "ab".z() + z().length
}
fun box(): String = if (Holder().use() == 4) "OK" else "FAIL"

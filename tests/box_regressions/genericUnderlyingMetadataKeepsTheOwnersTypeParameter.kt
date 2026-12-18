inline class ICInt<T : Int>(val value: T)
inline class ICIcInt<T : ICInt<Int>>(val value: T)
fun box(): String {
if (ICInt(1).value != 1) return "first"
return if (ICIcInt(ICInt(1)).value.value == 1) "OK" else "second"
}

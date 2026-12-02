class Widget(val a: Int, val b: Int)
fun Widget(a: Int): Widget = Widget(a, a)
fun <R, T1> single(create: (T1) -> R, sample: R): R = sample
fun box(): String {
    val widget = single(::Widget, Widget(1, 2))
    return if (widget.a == 1 && widget.b == 2) "OK" else "fail"
}

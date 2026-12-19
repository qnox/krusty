fun call1(f: (Int) -> Int, x: Int): Int = f(x)
fun call0(f: () -> Int): Int = f()
fun call2(f: (Int, Int) -> Int): Int = f(20, 22)
fun box(): String {
if (call1({ n -> n + 1 }, 41) != 42) return "f1"
if (call0({ 7 }) != 7) return "f2"
if (call1({ it * 2 }, 41) != 82) return "f3"
if (call2({ a, b -> a + b }) != 42) return "f4"
return "OK"
}

// WITH_STDLIB
fun box(): String {
var i = 0; var s = 0
do { i += 1; s += i } while (i < 5)
if (s != 15) return "f1"
var n = 0
do { n += 1; if (n == 3) continue; if (n > 6) break } while (n < 100)
if (n != 7) return "f2"
var only = 0
do { only += 1 } while (false)
if (only != 1) return "f3"
return "OK"
}

// WITH_STDLIB
fun box(): String {
var s = 0
for (i in 1..10) { if (i == 3) continue; if (i == 7) break; s += i }
if (s != 1 + 2 + 4 + 5 + 6) return "ffor"
var t = 0; var j = 0
while (j < 10) { j += 1; if (j % 2 == 0) continue; if (j > 7) break; t += j }
if (t != 1 + 3 + 5 + 7) return "fwhile"
var u = 0
for (a in 0 until 5) { for (b in 0 until 5) { if (b == 2) break; u += 1 } }
if (u != 10) return "fnest"
return "OK"
}

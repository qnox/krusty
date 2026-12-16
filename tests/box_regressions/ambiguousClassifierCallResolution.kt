// An ambiguous classifier contributes no constructors to a bare call, so resolution continues
// down the callable tower to enclosing, local, top-level, and synthetic functions.

// FILE: base.kt
package base

class Target(val label: String)

// FILE: p1.kt
package p1

typealias Boom = base.Target

fun Boom(msg: String, code: Int): base.Target = base.Target("$msg:$code")

// FILE: p2.kt
package p2

typealias Boom = base.Target

// FILE: c1.kt
package c1

class Distinct(val a: Int)

fun Distinct(label: String): String = "fn:$label"

// FILE: c2.kt
package c2

class Distinct(val a: Int, val b: Int)

// FILE: s1.kt
package s1

class IntArray
class Pair

// FILE: s2.kt
package s2

class IntArray
class Pair

// FILE: nested.kt
package nested

interface I1 {
    class Nested
}

interface I2 {
    class Nested
}

fun Nested(n: Int): String = "top:$n"

class MemberCase : I1, I2 {
    fun Nested(): String = "member"
    fun run(): String = Nested()
}

class LocalCase : I1, I2 {
    fun run(): String {
        fun Nested(): String = "local"
        return Nested()
    }
}

interface J1 {
    class NestedClass
}

interface J2 {
    class NestedClass
}

class NestedClass {
    fun tag(): String = "top-class"
}

class TopLevelCase : I1, I2 {
    fun run(): String = Nested(9)
}

class TopClassCase : J1, J2 {
    fun run() = NestedClass().tag()
}

// FILE: compete.kt
package compete

import s1.*
import s2.*

fun Pair(x: Int): String = "fn:$x"

fun competePair(): String = Pair(1) + ":" + Pair(2, 3).first

// FILE: box.kt
package caller

import c1.*
import c2.*
import nested.LocalCase
import nested.MemberCase
import nested.TopClassCase
import nested.TopLevelCase
import p1.*
import p2.*
import s1.*
import s2.*

val pairFirst = Pair(1, 2).first

fun box(): String {
    val a = Boom("err", 7).label
    val b = Distinct("hit")
    val c = MemberCase().run()
    val d = LocalCase().run()
    val e = TopLevelCase().run()
    val f = IntArray(3).size
    val g = pairFirst + Pair(3, 4).first
    val h = TopClassCase().run()
    val i = compete.competePair()
    return if (a == "err:7" && b == "fn:hit" && c == "member" && d == "local" && e == "top:9" && f == 3 && g == 4 && h == "top-class" && i == "fn:1:2") {
        "OK"
    } else {
        "FAIL:$a:$b:$c:$d:$e:$f:$g:$h:$i"
    }
}

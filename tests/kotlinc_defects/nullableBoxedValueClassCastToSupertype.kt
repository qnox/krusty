@JvmInline
value class Id(val value: Int)

// A nullable value class whose carrier is a primitive is a box here, and `as Any` casts it to a
// type that has no null.
fun asAny(id: Id?): Any = id as Any

// The upcast allows a `null`; the cast back to the value class does not.
fun throughAny(id: Id?): Any = id as Any? as Id

fun probe(cast: () -> Any): String = try {
    cast()
    "accepted"
} catch (e: NullPointerException) {
    "null pointer"
}

fun box(): String = probe { asAny(null) } + ", " + probe { throughAny(null) }

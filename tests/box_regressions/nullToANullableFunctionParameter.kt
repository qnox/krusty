// An explicitly nullable function parameter admits `null`. This is the source-level counterpart of
// the platform wrapper: both wrappers must survive classifier normalization.

fun take(f: ((String) -> String)?): String = if (f == null) "OK" else f("x")

fun box(): String = take(null)

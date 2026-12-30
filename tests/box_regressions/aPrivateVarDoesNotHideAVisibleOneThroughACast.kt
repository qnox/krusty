// A `var` the site cannot see is no candidate for a read or write through a smart-cast value,
// whichever type was proved first.

open class Keeper {
    private var p: Any = "hidden"
}

interface Named {
    var p: String
}

open class Holder {
    private var p: String = "hidden"
}

interface Boxed {
    var p: Any
}

class Both : Keeper(), Named {
    override var p: String = "O"
}

class Other : Holder(), Boxed {
    override var p: Any = "K"
}

fun which(value: String): String = value

fun which(value: Any): String = "" + value

fun named(value: Named): String {
    value as Keeper
    value.p = value.p
    return which(value.p)
}

fun boxed(value: Boxed): String {
    value as Holder
    value.p = value.p
    return which(value.p)
}

fun box(): String = named(Both()) + boxed(Other())

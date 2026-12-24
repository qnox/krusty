// A value narrowed twice is each of its types, so a generic extension on a supertype binds its
// variable from the constituent that names it (`Symbol<Prop>`), not from one that projects it.
interface Element
interface Declaration : Element
interface Owner<E> : Element where E : Owner<E>, E : Declaration

interface Base<E> where E : Owner<E>, E : Declaration
interface Symbol<D : Prop0<D>> : Base<D>
interface Prop0<P : Prop0<P>> : Declaration, Owner<P>
interface PropSymbol : Symbol<Prop>


class PropSymbolImpl : PropSymbol

fun <D> Base<D>.element(): D where D : Declaration, D : Owner<D> = Prop() as D

class Prop() : Prop0<Prop> {
    override fun toString() = "prop"
}

fun describe(symbol: Base<*>): String {
    if (symbol !is Symbol) return "not a symbol"
    if (symbol !is PropSymbol) return "not a property symbol"
    return symbol.element().toString()
}

fun box(): String {
    if (describe(PropSymbolImpl()) != "prop") return "FAIL"
    return "OK"
}

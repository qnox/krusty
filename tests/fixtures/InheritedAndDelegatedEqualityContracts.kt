// LANGUAGE: +StrictEquals

package delegation.contract

interface Left {
    override fun equals(@EqualityBound(Left::class) other: Any?): Boolean
}

interface Right {
    override fun equals(@EqualityBound(Right::class) other: Any?): Boolean
}

class Both : Left, Right {
    override fun equals(@EqualityBound(Both::class) other: Any?): Boolean = this === other
}

class ForwardFromNarrower(impl: Both) : Left by impl, Right

interface Refined : Left

class ForwardCompatible(impl: Refined) : Refined by impl, Left

open class Parent {
    override fun equals(other: Any?): Boolean = this === other
}

class InheritedConcrete : Parent(), Right

enum class InheritedEnum : Right { VALUE }

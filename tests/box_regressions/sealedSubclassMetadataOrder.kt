sealed class A {
    class C : A()
}

class B : A()

class D : A()

sealed class Base {
    class Z : Base()
    class A : Base()
}

class BaseSub : Base()

class Base_Sub : Base()

class Container {
    class C : Base()
    class A : Base()
}

fun evalA(a: A): Int = when (a) {
    is A.C -> 1
    is B -> 2
    is D -> 3
}

fun evalBase(base: Base): Int = when (base) {
    is Base.A -> 1
    is Base.Z -> 2
    is BaseSub -> 3
    is Base_Sub -> 4
    is Container.A -> 5
    is Container.C -> 6
}

fun box(): String {
    val aSum = evalA(A.C()) + evalA(B()) + evalA(D())
    if (aSum != 6) return "FAIL aSum=$aSum"
    val baseSum = evalBase(Base.A()) + evalBase(Base.Z()) + evalBase(BaseSub()) +
        evalBase(Base_Sub()) + evalBase(Container.A()) + evalBase(Container.C())
    if (baseSum != 21) return "FAIL baseSum=$baseSum"
    return "OK"
}

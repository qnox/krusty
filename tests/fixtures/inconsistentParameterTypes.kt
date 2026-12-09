// RUN_PIPELINE_TILL: FRONTEND
// ISSUE: KT-80492
// LANGUAGE: +CollectionLiterals
// RENDER_DIAGNOSTIC_ARGUMENTS

class MyList1<T> {
    typealias Self<U> = MyList1<U>
    companion object {
        operator fun <K> of(single: K?): Self<K> = Self()
        operator fun <L> of(vararg ls: L): Self<L> = Self()
    }
}

class MyList2<T> {
    typealias Self<U> = MyList2<U>
    companion object {
        operator fun <K> of(single: K & Any): Self<K> = Self()
        operator fun <L> of(vararg ls: L): Self<L> = Self()
    }
}

class MyList3<T> {
    typealias Self<U> = MyList3<U>
    companion object {
        operator fun <K> of(single: K): Self<K> = Self()
        operator fun <L> of(vararg ls: Int): Self<L> = Self()
    }
}

class MyList4<T> {
    typealias Self<U> = MyList4<U>
    class Box<B>
    companion object {
        operator fun <K> of(
            a: K,
            b: Box<K>,
            c: Box<out K>,
            d: Box<in K>,
            e: Box<*>,
            f: Box<K & Any>,
            g: Box<K?>,
            h: Box<String>,
            i: Box<K>?,
            j: () -> Box<K>,
        ): Self<K> = Self()

        operator fun <L> of(vararg ls: Box<L>): Self<L> = Self()
    }
}

class MyList5<T> {
    typealias Self<U> = MyList5<U>
    companion object {
        operator fun of(
            a: String?,
            b: java.lang.String,
            c: String,
            vararg ls: String,
        ): Self<String> = Self()
    }
}

/* GENERATED_FIR_TAGS: classDeclaration, companionObject, dnnType, functionDeclaration, functionalType, inProjection,
nestedClass, nullableType, objectDeclaration, operator, outProjection, starProjection, typeAliasDeclaration,
typeAliasDeclarationWithTypeParameter, typeParameter, vararg */

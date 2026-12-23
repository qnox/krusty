// Generic property reads cross the same erased-reference boundary as generic function results.
// `Pair<A, B>.first` is declared as `A` and therefore returns `Object`; after substituting
// `A = UInt`, the bridge must select the unsigned inline-class adapter from the semantic result
// type before mapping that type to its JVM carrier. This regression deliberately uses only a
// standard generic property so the rule cannot depend on a fixture, owner, or accessor spelling.

fun box(): String = if (Pair(5u, 1).first.toString() == "5") "OK" else "bad"

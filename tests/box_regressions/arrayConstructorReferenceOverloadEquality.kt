fun box(): String {
    val sized: (Int) -> IntArray = ::IntArray
    val filled: (Int, (Int) -> Int) -> IntArray = ::IntArray
    val sizedAgain: (Int) -> IntArray = ::IntArray
    if ((sized as Any) == (filled as Any)) return "fail: different overloads compare equal"
    if ((sized as Any) != (sizedAgain as Any)) return "fail: one overload compares unequal"
    val longs: (Int) -> LongArray = ::LongArray
    if ((sized as Any) == (longs as Any)) return "fail: same-arity constructors compare equal"
    return "OK"
}

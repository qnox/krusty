fun box(): String {
    val s = UIntRange::start
    if (s.name != "start") return "fail start: ${s.name}"
    val e = UIntRange::endInclusive
    if (e.name != "endInclusive") return "fail endInclusive: ${e.name}"
    return "OK"
}

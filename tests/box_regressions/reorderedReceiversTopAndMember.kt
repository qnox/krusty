fun Double.ext(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"
fun mkDouble(log: StringBuilder): Double {
    log.append("recv_")
    return 1.0
}

class Host {
    fun mem(a: Int, b: Long): String = "${a}_${b}"
    fun Double.memExt(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"

    fun run(dParam: Double, hostParam: Host, log: StringBuilder): String {
        val dVal = 1.0
        var dVar = 1.0
        val hVal = Host()
        var hVar = Host()
        val r1 = 1.0.ext(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r2 = dParam.ext(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r3 = dVal.ext(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r4 = dVar.ext(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r5 = mkDouble(log).ext(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r6 = this.mem(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r7 = hostParam.mem(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r8 = hVal.mem(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r9 = hVar.mem(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r10 = Host().mem(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r11 = 1.0.memExt(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r12 = dVal.memExt(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r13 = dVar.memExt(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r14 = mkDouble(log).memExt(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        return "$r1|$r2|$r3|$r4|$r5|$r6|$r7|$r8|$r9|$r10|$r11|$r12|$r13|$r14|$log"
    }
}

fun box(): String {
    val log = StringBuilder()
    val res = Host().run(1.0, Host(), log)
    val expected = "1_1_2|1_1_2|1_1_2|1_1_2|1_1_2|1_2|1_2|1_2|1_2|1_2|1_1_2|1_1_2|1_1_2|1_1_2|1_0_1_0_1_0_1_0_recv_1_0_1_0_1_0_1_0_1_0_1_0_1_0_1_0_1_0_recv_1_0_"
    return if (res == expected) "OK" else "fail: $res"
}

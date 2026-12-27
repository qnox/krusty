fun box(): String {
    val a = 1
    val b = "x"
    val template = """x
${a}
y${b}
z"""
    return if (template == "x\n1\nyx\nz") "OK" else template
}

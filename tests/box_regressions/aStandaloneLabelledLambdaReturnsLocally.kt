// WITH_STDLIB
// A labelled lambda VALUE — not an argument, so never spliced. Its `return@lbl` is a local return
// from the closure method itself, which the closure route lowers correctly; recording the label must
// not make the return-lowering guard mistake it for an unmodelled splice and skip the file. The
// splice form of such a lambda is withheld, since splicing would turn that same return non-local.
fun box(): String {
  val f = lbl@{ x: Int -> if (x > 1) return@lbl "big"; "small" }
  val r = f(2) + f(0)
  return if (r == "bigsmall") "OK" else "r=$r"
}

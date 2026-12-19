// A generic inline extension's receiver is physically its first erased argument. This exercises the
// shared callable-slot coercion with a USER value class rather than an unsigned builtin: specializing
// `T.let` to `Ticket` leaves the logical receiver as `Ticket` while the JVM descriptor still takes
// `Object`. The receiver must therefore be boxed through `Ticket.box-impl` before inline routing;
// boxing only the `Int` carrier would verify but fail the spliced lambda's `Ticket` cast.
// 
// Keeping a non-builtin case beside the unsigned regressions prevents the representation fix from
// shrinking back into a classifier list or unsigned-only emitter branch.

OPTIONAL_JVM_INLINE_ANNOTATION value class Ticket(val raw: Int)
fun make(): Ticket = Ticket(7)
fun box(): String = make().let { if (it.raw == 7) "OK" else "bad" }

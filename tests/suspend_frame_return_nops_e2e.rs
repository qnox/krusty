//! A same-module inline function that ends in `suspendCoroutineUninterceptedOrReturn` returns the
//! suspension's result. kotlinc's inliner writes the lambda's final return as a `nop` on the closing
//! line of the block, in a coroutine state machine too:
//!
//! * where the body never falls off its end (an inlined `Nothing` loop left through `return@label`)
//!   the join keeps that `nop`;
//! * where the caller discards the result (`Unit`) the `nop` comes before the pop of the result,
//!   with the function frame's locals ending in between.
//!
//! PLATFORM-SPECIFIC: the bytes are the JVM's. The Native and Wasm lanes cannot compile this
//! program yet, so it is not a shared box regression.
use super::common;

#[test]
fn a_suspension_returned_from_an_inlined_function_keeps_kotlincs_nops() {
    let src = "package park\n\
               \n\
               import kotlin.coroutines.*\n\
               import kotlin.coroutines.intrinsics.*\n\
               \n\
               inline fun loopUntilReturned(action: (Int) -> Unit): Nothing {\n\
               \x20   var round = 0\n\
               \x20   while (true) action(round++)\n\
               }\n\
               \n\
               internal suspend inline fun <T> parkWith(crossinline block: (Continuation<T>) -> Unit): T =\n\
               \x20   suspendCoroutineUninterceptedOrReturn { uCont ->\n\
               \x20       block(uCont.intercepted())\n\
               \x20       COROUTINE_SUSPENDED\n\
               \x20   }\n\
               \n\
               class Latch {\n\
               \x20   private var waiter: Continuation<Int>? = null\n\
               \x20   private var unitWaiter: Continuation<Unit>? = null\n\
               \n\
               \x20   private suspend fun park(): Int = parkWith<Int> sc@{ cont ->\n\
               \x20       loopUntilReturned { round ->\n\
               \x20           if (round == 2) {\n\
               \x20               waiter = cont\n\
               \x20               return@sc\n\
               \x20           }\n\
               \x20       }\n\
               \x20   }\n\
               \n\
               \x20   private suspend fun parkUnit() = parkWith<Unit> sc@{ cont ->\n\
               \x20       loopUntilReturned { round ->\n\
               \x20           if (round == 2) {\n\
               \x20               unitWaiter = cont\n\
               \x20               return@sc\n\
               \x20           }\n\
               \x20       }\n\
               \x20   }\n\
               \n\
               \x20   suspend fun acquire(): Int = park() + 1\n\
               \n\
               \x20   suspend fun acquireUnit() {\n\
               \x20       parkUnit()\n\
               \x20   }\n\
               }\n";
    common::byte_diff_against_kotlinc_cp(
        "SuspendFrameReturnNops",
        src,
        "park/Latch",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .expect("park/Latch byte-identical to kotlinc");
}

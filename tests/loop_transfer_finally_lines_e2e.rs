//! Loop transfers (`break` / `continue`) leaving `try`/`finally` mark their line once before
//! finalizers, whereas rewritten inline returns (`return` / `return@label`) restore their line
//! after finalizers and result reloads at the physical jump, matching kotlinc.

use super::common;

const SOURCE: &str = r#"
var log = ""

inline fun runUnit(block: () -> Unit) {
    block()
}

inline fun inlineIntFun(b: Boolean): Int {
    try {
        if (b) return 7
    } finally {
        log += "f"
    }
    return 2
}

inline fun inlineUnitFun(b: Boolean) {
    try {
        if (b) return
    } finally {
        log += "f"
    }
    log += "a"
}

fun breakInDoWhileFinally(): String {
    val sb = StringBuilder()
    do {
        try {
            break
        } finally {
            sb.append("F1")
        }
    } while (false)

    var stop = false
    while (!stop) {
        try {
            stop = true
            continue
        } finally {
            sb.append("F2")
        }
    }
    return sb.toString()
}

fun breakInForFinally(): Int {
    var acc = 0
    for (i in 0..3) {
        try {
            if (i == 2) break
            acc += i
        } finally {
            acc += 10
        }
    }
    return acc
}

fun continueInWhileTrueFinally(): Int {
    var x = 0
    while (true) {
        try {
            if (x < 10)
                x++
            else
                break
        } finally {
            x++
        }
    }
    return x
}

fun continueInWhileCondFinally(): Int {
    var x = 0
    while (x < 10) {
        try {
            x++
            continue
        } finally {
            x++
        }
    }
    return x
}

fun breakWithLiveOperand(x: Int): Int {
    var acc = 0
    for (i in 0..2) {
        try {
            acc = x + (if (i == 1) break else i)
        } finally {
            acc += 100
        }
    }
    return acc
}

fun inlineUnitReturnInFinally(b: Boolean): String {
    log = ""
    runUnit {
        try {
            if (b) return@runUnit
            log += "b"
        } finally {
            log += "f"
        }
    }
    return log
}

fun callInlineIntFun(b: Boolean): Int {
    log = ""
    return inlineIntFun(b)
}

fun callInlineUnitFun(b: Boolean): String {
    log = ""
    inlineUnitFun(b)
    return log
}

fun box(): String {
    if (breakInDoWhileFinally() != "F1F2") return "FAIL 1"
    if (breakInForFinally() != 31) return "FAIL 2"
    if (continueInWhileTrueFinally() != 11) return "FAIL 3"
    if (continueInWhileCondFinally() != 10) return "FAIL 4"
    if (breakWithLiveOperand(5) != 205) return "FAIL 5"
    if (inlineUnitReturnInFinally(true) != "f") return "FAIL 6"
    if (inlineUnitReturnInFinally(false) != "bf") return "FAIL 7"
    if (callInlineIntFun(true) != 7 || log != "f") return "FAIL 8"
    if (callInlineIntFun(false) != 2 || log != "f") return "FAIL 9"
    if (callInlineUnitFun(true) != "f") return "FAIL 10"
    if (callInlineUnitFun(false) != "fa") return "FAIL 11"
    return "OK"
}
"#;

#[test]
fn loop_transfer_finally_lines_match_kotlinc() {
    let classes =
        common::classes_against_kotlinc_module(&[("LoopTransferFinallyLines.kt", SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn loop_transfer_finally_keeps_behavior() {
    common::expect_box_same_as_kotlinc(SOURCE, "LoopTransferFinallyLines");
}

// A trailing comma after the last entry, then the `;` on its own line, then a secondary
// constructor whose parameters start on the next line (kotlin's `LanguageFeature`). The `;` ends
// the entry list even after the comma, so `constructor(` is a member and not an entry named
// `constructor` whose arguments fail to parse at `: Int`.

enum class Flag(val since: Int?, val issue: String) {
    A(since = 1, issue = "K"),
    B(2),
    ;

    constructor(
        since: Int?
    ) : this(since, issue = "OK")
}

fun box(): String = if (Flag.A.issue == "K") Flag.B.issue else "FAIL"

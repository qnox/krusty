// TARGET_BACKEND: JVM
// FULL_JDK
// WITH_STDLIB
// PLATFORM-SPECIFIC: the checked value is a Java call, and the temporary is the JVM backend's.

// kotlinc marks the implicit not-null check of a returned Java value at the line of the last
// smart-cast read inside it. When that is not the line the call ends on, the check keeps its
// temporary (`astore; aload; check; aload`); on one line it is folded into a `dup`.
import java.util.Optional

class User(val name: String?, val picture: String?)

class Profile(val sub: String, val name: String?, val picture: String?)

fun spread(user: User, sub: String): Optional<Profile> {
    if (user.name != null) {
        return Optional.of(
            Profile(
                sub,
                user.name,
                user.picture,
            ),
        )
    }
    return Optional.empty()
}

fun tail(user: User?, sub: String): Optional<Profile> {
    if (user?.name != null) {
        return Optional.of(Profile(sub,
            user.name,
            user.picture))
    }
    return Optional.empty()
}

fun oneLine(user: User, sub: String): Optional<Profile> {
    if (user.name != null) {
        return Optional.of(Profile(sub, user.name, user.picture))
    }
    return Optional.empty()
}

fun box(): String {
    if (spread(User("n", "p"), "s").get().name != "n") return "FAIL spread"
    if (tail(User("n", "p"), "s").get().picture != "p") return "FAIL tail"
    if (oneLine(User("n", "p"), "s").get().sub != "s") return "FAIL oneLine"
    if (spread(User(null, "p"), "s").isPresent) return "FAIL absent"
    return "OK"
}

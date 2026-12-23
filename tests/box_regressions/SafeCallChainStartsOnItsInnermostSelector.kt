class Account(val owner: Owner?)

class Owner(val contact: Contact?)

class Contact(val email: String?)

fun email(account: Account?): String? {
    val found =
        account
            ?.owner
            ?.contact
            ?.email
    return found
}

fun domain(account: Account?): String? =
    account
        ?.owner
        ?.contact
        ?.email
        ?.substringAfter('@')

class Directory(val accounts: Map<String, Account?>) {
    operator fun get(key: String): Account? = accounts[key]
}

fun emailOf(directory: Directory, key: String): String? {
    val found =
        directory
            .get(key)
            ?.owner
            ?.contact
            ?.email
    return found
}

fun box(): String {
    val directory = Directory(mapOf("a" to Account(Owner(Contact("a@b.c")))))
    if (emailOf(directory, "a") != "a@b.c") return "FAIL: call receiver"
    if (emailOf(directory, "b") != null) return "FAIL: missing key"

    if (email(null) != null) return "FAIL: null account"
    if (email(Account(null)) != null) return "FAIL: no owner"
    if (email(Account(Owner(null))) != null) return "FAIL: no contact"
    if (email(Account(Owner(Contact("a@b.c")))) != "a@b.c") return "FAIL: full chain"
    if (domain(Account(Owner(Contact("a@b.c")))) != "b.c") return "FAIL: domain"
    if (domain(Account(Owner(Contact(null)))) != null) return "FAIL: no email"
    return "OK"
}

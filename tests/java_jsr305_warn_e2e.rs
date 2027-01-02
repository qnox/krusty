//! JSR-305 qualifiers at kotlinc's default `warn` level: the Java types stay flexible, and a
//! nullable argument for a non-null parameter is reported.

use std::path::PathBuf;

use super::common;
use super::java_jsr305_strict_e2e::compile_java;

/// Both compilers accept `kotlin` under `flags` and report the same warnings.
fn assert_warns_like_kotlinc(
    kotlin: &str,
    classpath: &[PathBuf],
    flags: &[&str],
    expected: &[&str],
) {
    let flags: Vec<String> = flags.iter().map(|flag| flag.to_string()).collect();
    let result =
        common::compiler_diagnostics_with_shared_args(&[("Use.kt", kotlin)], classpath, &flags);
    assert_eq!(result.krusty_code, 0, "{}", result.krusty_stderr);
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    let render = |output: &str| {
        common::compiler_warnings(output)
            .iter()
            .map(|warning| {
                format!(
                    "{}:{}:{}: {}",
                    warning.file, warning.line, warning.column, warning.message
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(render(&result.reference_stderr), expected);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    assert_eq!(render(&krusty_output), expected, "{krusty_output}");
}

fn mismatch(position: &str, actual: &str, expected: &str) -> String {
    format!(
        "Use.kt:{position}: Java type mismatch: inferred type is '{actual}', but '{expected}' was expected."
    )
}

const DEFAULTED: &[(&str, &str)] = &[
    (
        "lib/package-info.java",
        "@javax.annotation.ParametersAreNonnullByDefault\npackage lib;\n",
    ),
    (
        "lib/Api.java",
        "package lib;\n\
         import java.util.List;\n\
         public class Api<T> {\n\
         \x20   public Api() {}\n\
         \x20   public Api(String s) {}\n\
         \x20   public void save(String s) {}\n\
         \x20   public void keep(T t) {}\n\
         \x20   public <U> void take(U u) {}\n\
         \x20   public void all(List<String> items) {}\n\
         \x20   public void each(String... items) {}\n\
         \x20   public static void count(Integer n) {}\n\
         }\n",
    ),
];

#[test]
fn a_nullable_argument_for_a_defaulted_parameter_is_reported() {
    let classpath = compile_java(DEFAULTED);
    let kotlin = "import lib.Api\n\
        \n\
        fun use(api: Api<String>, nullable: Api<String?>, s: String?, i: Int?) {\n\
        \x20   api.save(null)\n\
        \x20   api.save(s)\n\
        \x20   api.keep(s)\n\
        \x20   api.take(s)\n\
        \x20   api.take<String?>(s)\n\
        \x20   api.all(null)\n\
        \x20   api.each(s, null)\n\
        \x20   Api<Int>(s)\n\
        \x20   Api.count(i)\n\
        \x20   nullable.keep(s)\n\
        \x20   if (s != null) api.save(s)\n\
        }\n";
    let expected = [
        mismatch("4:14", "Nothing?", "String"),
        mismatch("5:14", "String?", "String"),
        mismatch("6:14", "String?", "String"),
        mismatch("7:14", "String?", "String"),
        mismatch("8:23", "String?", "String"),
        mismatch("9:13", "Nothing?", "(Mutable)List<String!>"),
        mismatch("11:14", "String?", "String"),
        mismatch("12:15", "Int?", "Int"),
        mismatch("13:19", "String?", "String"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

/// androidx's `@RecentlyNonNull` is only reported, whatever `-Xjsr305` says.
#[test]
fn a_recently_non_null_parameter_is_reported() {
    let classpath = compile_java(&[
        (
            "androidx/annotation/RecentlyNonNull.java",
            "package androidx.annotation;\n\
             public @interface RecentlyNonNull {}\n",
        ),
        (
            "lib/Recent.java",
            "package lib;\n\
             public class Recent {\n\
             \x20   public static void save(@androidx.annotation.RecentlyNonNull String s) {}\n\
             }\n",
        ),
    ]);
    let kotlin = "import lib.Recent\n\
        \n\
        fun use(s: String?) = Recent.save(s)\n";
    let expected = mismatch("3:35", "String?", "String");
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &[&expected]);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[&expected]);
}

/// The innermost default decides: a `warn` one on a class replaces the `strict` one of its package.
#[test]
fn a_warn_default_replaces_an_outer_strict_one() {
    let classpath = compile_java(&[
        (
            "lib/package-info.java",
            "@javax.annotation.ParametersAreNonnullByDefault\npackage lib;\n",
        ),
        (
            "lib/Lenient.java",
            "package lib;\n\
             import java.lang.annotation.*;\n\
             @javax.annotation.Nonnull\n\
             @javax.annotation.meta.TypeQualifierDefault(ElementType.PARAMETER)\n\
             @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface Lenient {}\n",
        ),
        (
            "lib/Api.java",
            "package lib;\n\
             @Lenient\n\
             public class Api {\n\
             \x20   public static void save(String s) {}\n\
             }\n",
        ),
    ]);
    let kotlin = "import lib.Api\n\
        \n\
        fun use(s: String?) = Api.save(s)\n";
    let expected = mismatch("3:32", "String?", "String");
    let flags = ["-Xjsr305=strict", "-Xjsr305=@lib.Lenient:warn"];
    assert_warns_like_kotlinc(kotlin, &classpath, &flags, &[&expected]);
}

/// An operator convention passes its operands to the same Java parameters a named call does.
#[test]
fn a_nullable_operand_of_an_operator_is_reported() {
    let classpath = compile_java(&[
        (
            "lib/package-info.java",
            "@javax.annotation.ParametersAreNonnullByDefault\npackage lib;\n",
        ),
        (
            "lib/Box.java",
            "package lib;\n\
             public class Box {\n\
             \x20   public Box plus(String x) { return this; }\n\
             \x20   public String get(String k) { return k; }\n\
             \x20   public void set(String k, String v) {}\n\
             \x20   public boolean contains(String k) { return true; }\n\
             \x20   public int compareTo(String k) { return 0; }\n\
             }\n",
        ),
    ]);
    let kotlin = "import lib.Box\n\
        \n\
        fun use(box: Box, s: String?) {\n\
        \x20   val a = box + s\n\
        \x20   val b = box[s]\n\
        \x20   box[s] = s\n\
        \x20   val c = s in box\n\
        \x20   val d = box < s\n\
        \x20   box[s] += \"x\"\n\
        \x20   var e = box\n\
        \x20   e += s\n\
        \x20   when (s) { in box -> {} }\n\
        }\n";
    let expected = [
        "4:19", "5:17", "6:9", "6:14", "7:13", "8:19", "9:9", "11:10", "12:16",
    ]
    .map(|position| mismatch(position, "String?", "String"));
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
}

fn unsafe_receiver(position: &str, receiver: &str) -> String {
    format!(
        "Use.kt:{position}: unsafe call on receiver of nullable type '{receiver}'. Consider using \
         a safe call '?.' or non-null asserted call '!!.'."
    )
}

/// A result a JSR-305 default states as possibly `null` is only reported where it is used as if it
/// were not: by a member or by an extension whose receiver rejects `null`.
#[test]
fn a_possibly_null_result_used_as_a_receiver_is_reported() {
    let classpath = compile_java(&[
        (
            "lib/MaybeResults.java",
            "package lib;\n\
             import java.lang.annotation.*;\n\
             @javax.annotation.Nonnull(when = javax.annotation.meta.When.MAYBE)\n\
             @javax.annotation.meta.TypeQualifierDefault(ElementType.METHOD)\n\
             @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface MaybeResults {}\n",
        ),
        (
            "lib/Api.java",
            "package lib;\n\
             import java.util.List;\n\
             public class Api {\n\
             \x20   public int size;\n\
             \x20   @MaybeResults public String text() { return null; }\n\
             \x20   @MaybeResults public List<String> all() { return null; }\n\
             \x20   @MaybeResults public Api self() { return null; }\n\
             }\n",
        ),
    ]);
    let kotlin = "import lib.Api\n\
        \n\
        fun keep(value: Any?) {}\n\
        fun <T> same(value: T): T = value\n\
        fun String.shout() = this\n\
        \n\
        fun use(api: Api) {\n\
        \x20   val a = api.text().length\n\
        \x20   val b = api.self().text()\n\
        \x20   val text = api.text()\n\
        \x20   val c = text.length\n\
        \x20   val d = same(api.text()).length\n\
        \x20   val e = api.text().shout()\n\
        \x20   val f = api.text()[0]\n\
        \x20   for (item in api.all()) {}\n\
        \x20   api.self().size = 1\n\
        \x20   val g = api.text().orEmpty()\n\
        \x20   val h = api.text()?.length\n\
        \x20   val i = api.text() + \"x\"\n\
        \x20   val j = if (api.text() != null) api.text().length else 0\n\
        }\n\
        \n\
        fun proven(api: Api) {\n\
        \x20   val checked = api.text()\n\
        \x20   if (checked != null) keep(checked.length)\n\
        \x20   val returned = api.text()\n\
        \x20   if (returned == null) return\n\
        \x20   keep(returned.length)\n\
        \x20   val asserted = api.text()\n\
        \x20   asserted!!\n\
        \x20   keep(asserted.length)\n\
        \x20   val defaulted = api.text() ?: return\n\
        \x20   keep(defaulted.length)\n\
        \x20   var written = api.text()\n\
        \x20   if (written != null) keep(written.length)\n\
        \x20   written = api.text()\n\
        \x20   keep(written.length)\n\
        }\n";
    let expected = [
        unsafe_receiver("8:13", "String?"),
        unsafe_receiver("9:13", "Api?"),
        unsafe_receiver("11:13", "String?"),
        unsafe_receiver("12:13", "String?"),
        unsafe_receiver("13:13", "String?"),
        unsafe_receiver("14:13", "String?"),
        unsafe_receiver("15:18", "(Mutable)List<String!>?"),
        unsafe_receiver("16:5", "Api?"),
        unsafe_receiver("19:13", "String?"),
        unsafe_receiver("20:37", "String?"),
        unsafe_receiver("37:10", "String?"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

/// androidx's `@RecentlyNullable` is only reported.
#[test]
fn a_recently_nullable_result_is_reported() {
    let classpath = compile_java(&[
        (
            "androidx/annotation/RecentlyNullable.java",
            "package androidx.annotation;\n\
             public @interface RecentlyNullable {}\n",
        ),
        (
            "lib/Recent.java",
            "package lib;\n\
             public class Recent {\n\
             \x20   @androidx.annotation.RecentlyNullable\n\
             \x20   public static String text() { return null; }\n\
             \x20   @androidx.annotation.RecentlyNullable\n\
             \x20   public String name() { return null; }\n\
             }\n",
        ),
    ]);
    let kotlin = "import lib.Recent\n\
        \n\
        fun text() = Recent.text().length\n\
        fun name(recent: Recent) = recent.name().length\n";
    let expected = [
        unsafe_receiver("3:14", "String?"),
        unsafe_receiver("4:28", "String?"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
}

/// The same result committed to a type that rejects `null` is a mismatch, until data flow proves
/// it is not `null`.
#[test]
fn a_possibly_null_result_passed_where_null_is_rejected_is_reported() {
    let classpath = compile_java(&[
        (
            "lib/MaybeResults.java",
            "package lib;\n\
             import java.lang.annotation.*;\n\
             @javax.annotation.Nonnull(when = javax.annotation.meta.When.MAYBE)\n\
             @javax.annotation.meta.TypeQualifierDefault(ElementType.METHOD)\n\
             @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface MaybeResults {}\n",
        ),
        (
            "lib/Api.java",
            "package lib;\n\
             import java.util.List;\n\
             public class Api {\n\
             \x20   @MaybeResults public String text() { return null; }\n\
             \x20   @MaybeResults public List<String> all() { return null; }\n\
             \x20   public static void save(String s) {}\n\
             }\n",
        ),
    ]);
    let kotlin = "import lib.Api\n\
        \n\
        fun take(value: String) {}\n\
        fun takeAny(value: String?) {}\n\
        fun <T> same(value: T) {}\n\
        \n\
        fun use(api: Api, flag: Boolean) {\n\
        \x20   val a: String = api.text()\n\
        \x20   val b: Any = api.text()\n\
        \x20   val c: String? = api.text()\n\
        \x20   take(api.text())\n\
        \x20   takeAny(api.text())\n\
        \x20   same(api.text())\n\
        \x20   val d: List<String> = api.all()\n\
        \x20   var e = \"\"\n\
        \x20   e = api.text()\n\
        \x20   val f: String = if (flag) api.text() else \"\"\n\
        \x20   val g = api.text()\n\
        \x20   take(g)\n\
        \x20   if (g != null) take(g)\n\
        \x20   take(api.text() ?: \"\")\n\
        \x20   take(api.text()!!)\n\
        \x20   val h: String = if (flag) api.text() else api.text()\n\
        \x20   val i: String = run { api.text() }\n\
        \x20   val j: String = (api.text())\n\
        }\n\
        \n\
        fun block(api: Api): String {\n\
        \x20   return api.text()\n\
        }\n\
        \n\
        fun expression(api: Api): String = api.text()\n";
    let expected = [
        mismatch("8:21", "String?", "String"),
        mismatch("9:18", "String?", "Any"),
        mismatch("11:10", "String?", "String"),
        mismatch("14:27", "(Mutable)List<String!>?", "List<String>"),
        mismatch("16:9", "String?", "String"),
        mismatch("19:10", "String?", "String"),
        mismatch("24:21", "String?", "String"),
        mismatch("25:22", "String?", "String"),
        mismatch("29:12", "String?", "String"),
        mismatch("32:36", "String?", "String"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

/// An operator convention, a loop or a property write that selects an extension declared on a
/// nullable receiver is safe on a possibly-null result; `in` reports its container.
#[test]
fn a_possibly_null_result_reaching_a_nullable_receiver_convention_is_not_reported() {
    let classpath = compile_java(&[
        (
            "lib/MaybeResults.java",
            "package lib;\n\
             import java.lang.annotation.*;\n\
             @javax.annotation.Nonnull(when = javax.annotation.meta.When.MAYBE)\n\
             @javax.annotation.meta.TypeQualifierDefault(ElementType.METHOD)\n\
             @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface MaybeResults {}\n",
        ),
        (
            "lib/Api.java",
            "package lib;\n\
             import java.util.List;\n\
             public class Api {\n\
             \x20   @MaybeResults public Api self() { return null; }\n\
             \x20   @MaybeResults public List<String> all() { return null; }\n\
             }\n",
        ),
    ]);
    let kotlin = "import lib.Api\n\
        \n\
        fun keep(value: Any?) {}\n\
        operator fun Api?.plus(n: Int) = n\n\
        operator fun Api?.unaryMinus() = 1\n\
        operator fun Api?.get(n: Int) = n\n\
        operator fun Api?.set(n: Int, value: Int) {}\n\
        operator fun Api?.iterator() = listOf(1).iterator()\n\
        operator fun Api?.compareTo(n: Int) = n\n\
        operator fun Api?.contains(n: Int) = true\n\
        var Api?.mark: Int\n\
        \x20   get() = 0\n\
        \x20   set(value) {}\n\
        \n\
        fun use(api: Api) {\n\
        \x20   keep(api.self() + 1)\n\
        \x20   keep(-api.self())\n\
        \x20   keep(api.self()[0])\n\
        \x20   api.self()[0] = 1\n\
        \x20   for (item in api.self()) keep(item)\n\
        \x20   keep(api.self() < 1)\n\
        \x20   keep(1 in api.self())\n\
        \x20   api.self().mark = 1\n\
        \x20   keep(api.self().mark)\n\
        \x20   keep(\"a\" in api.all())\n\
        }\n";
    let expected = unsafe_receiver("25:17", "(Mutable)List<String!>?");
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &[&expected]);
}

/// A field takes the qualifiers a method's result takes, its own default annotations included.
const MAYBE_FIELDS: &[(&str, &str)] = &[
    (
        "lib/MaybeFields.java",
        "package lib;\n\
         import java.lang.annotation.*;\n\
         @javax.annotation.Nonnull(when = javax.annotation.meta.When.MAYBE)\n\
         @javax.annotation.meta.TypeQualifierDefault(ElementType.FIELD)\n\
         @Retention(RetentionPolicy.RUNTIME)\n\
         public @interface MaybeFields {}\n",
    ),
    (
        "lib/Fields.java",
        "package lib;\n\
         import java.util.List;\n\
         public class Fields {\n\
         \x20   @MaybeFields public String text;\n\
         \x20   @MaybeFields public final String fixed = null;\n\
         \x20   @MaybeFields public List<String> all;\n\
         \x20   @MaybeFields public static String shared;\n\
         \x20   @MaybeFields public static final String CONSTANT = \"c\";\n\
         \x20   public static class Sub extends Fields {}\n\
         }\n",
    ),
];

#[test]
fn a_possibly_null_field_is_reported_like_a_result() {
    let classpath = compile_java(MAYBE_FIELDS);
    let kotlin = "import lib.Fields\n\
        \n\
        fun keep(value: Any?) {}\n\
        \n\
        class Inside : Fields() {\n\
        \x20   fun use() = keep(text.length + this.text.length + shared.length)\n\
        }\n\
        \n\
        fun use(fields: Fields) {\n\
        \x20   keep(fields.text.length)\n\
        \x20   keep(Fields.shared.length)\n\
        \x20   keep(Fields.Sub.shared.length)\n\
        \x20   keep(Fields.CONSTANT.length)\n\
        \x20   keep(fields.all.size)\n\
        \x20   val member: String = fields.text\n\
        \x20   val static: String = Fields.shared\n\
        \x20   val local = fields.text\n\
        \x20   if (local != null) keep(local.length)\n\
        \x20   if (fields.fixed != null) keep(fields.fixed.length)\n\
        \x20   fields.text = \"a\"\n\
        \x20   keep(fields.text.length)\n\
        }\n";
    let expected = [
        unsafe_receiver("6:22", "String?"),
        unsafe_receiver("6:36", "String?"),
        unsafe_receiver("6:55", "String?"),
        unsafe_receiver("10:10", "String?"),
        unsafe_receiver("11:10", "String?"),
        unsafe_receiver("12:10", "String?"),
        unsafe_receiver("14:10", "(Mutable)List<String!>?"),
        mismatch("15:26", "String?", "String"),
        mismatch("16:26", "String?", "String"),
        unsafe_receiver("19:36", "String?"),
        unsafe_receiver("21:10", "String?"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

const MAYBE_RESULTS: &[(&str, &str)] = &[
    (
        "lib/MaybeResults.java",
        "package lib;\n\
         import java.lang.annotation.*;\n\
         @javax.annotation.Nonnull(when = javax.annotation.meta.When.MAYBE)\n\
         @javax.annotation.meta.TypeQualifierDefault(ElementType.METHOD)\n\
         @Retention(RetentionPolicy.RUNTIME)\n\
         public @interface MaybeResults {}\n",
    ),
    (
        "lib/Source.java",
        "package lib;\n\
         public class Source {\n\
         \x20   @MaybeResults public static String maybe() { return null; }\n\
         \x20   @MaybeResults public static <T> T pick() { return null; }\n\
         }\n",
    ),
];

#[test]
fn a_possibly_null_value_is_followed_through_branches_and_type_arguments() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        \n\
        class Box<T>(val item: T) { fun get(): T = item }\n\
        \n\
        fun keep(value: Any?) {}\n\
        \n\
        fun branches(c: Boolean, n: Int) {\n\
        \x20   keep((if (c) maybe() else maybe()).length)\n\
        \x20   keep((when (n) { 1 -> maybe()\n\
        \x20       else -> maybe() }).length)\n\
        \x20   keep((try { maybe() } catch (e: Exception) { maybe() }).length)\n\
        \x20   keep((if (c) maybe() else \"\").length)\n\
        \x20   keep((if (c) maybe() else throw RuntimeException()).length)\n\
        \x20   keep((maybe() ?: maybe()).length)\n\
        \x20   val local = if (c) maybe() else maybe()\n\
        \x20   keep(local.length)\n\
        \x20   val typed: String = if (c) maybe() else maybe()\n\
        }\n\
        \n\
        fun arguments() {\n\
        \x20   keep(Box(maybe()).item.length)\n\
        \x20   keep(Box(maybe()).get().length)\n\
        \x20   val box = Box(maybe())\n\
        \x20   keep(box.item.length)\n\
        \x20   keep(listOf(maybe())[0].length)\n\
        \x20   keep(listOf(maybe()).first().length)\n\
        \x20   keep(arrayOf(maybe())[0].length)\n\
        \x20   for (each in listOf(maybe())) keep(each.length)\n\
        \x20   keep(Box(\"\").item.length)\n\
        }\n";
    let expected = [
        unsafe_receiver("8:11", "String?"),
        unsafe_receiver("9:11", "String?"),
        unsafe_receiver("11:11", "String?"),
        unsafe_receiver("16:10", "String?"),
        unsafe_receiver("21:10", "String?"),
        unsafe_receiver("22:10", "String?"),
        unsafe_receiver("24:10", "String?"),
        unsafe_receiver("25:10", "String?"),
        unsafe_receiver("26:10", "String?"),
        unsafe_receiver("27:10", "String?"),
        unsafe_receiver("28:40", "String?"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

#[test]
fn a_possibly_null_conditional_is_reported_as_an_argument() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        \n\
        var kept: String = \"\"\n\
        \n\
        class Sink { operator fun plus(s: String) = s\n\
        \x20   operator fun get(s: String) = s }\n\
        \n\
        fun take(s: String) {}\n\
        fun all(vararg s: String) {}\n\
        \n\
        fun arguments(c: Boolean, items: MutableList<String>) {\n\
        \x20   take(if (c) maybe() else maybe())\n\
        \x20   take(when { c -> maybe()\n\
        \x20       else -> maybe() })\n\
        \x20   take(try { maybe() } catch (e: Exception) { maybe() })\n\
        \x20   take((if (c) maybe() else maybe()))\n\
        \x20   Sink() + if (c) maybe() else maybe()\n\
        \x20   Sink()[if (c) maybe() else maybe()]\n\
        \x20   items[0] = if (c) maybe() else maybe()\n\
        \x20   take(if (c) maybe() else \"\")\n\
        \x20   all(maybe(), \"\")\n\
        \x20   all(\"\", if (c) maybe() else maybe())\n\
        }\n\
        \n\
        fun committed(c: Boolean): String {\n\
        \x20   val typed: String = if (c) maybe() else maybe()\n\
        \x20   kept = if (c) maybe() else maybe()\n\
        \x20   return if (c) maybe() else maybe()\n\
        }\n\
        \n\
        fun body(c: Boolean): String = if (c) maybe() else maybe()\n";
    let expected = [
        mismatch("12:10", "String?", "String"),
        mismatch("13:10", "String?", "String"),
        mismatch("15:10", "String?", "String"),
        mismatch("16:11", "String?", "String"),
        mismatch("17:14", "String?", "String"),
        mismatch("18:12", "String?", "String"),
        mismatch("19:16", "String?", "String"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

#[test]
fn a_lambda_parameter_keeps_the_mark_of_the_value_it_takes() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        \n\
        class Holder<T>(val value: T) { fun use(block: (T) -> Unit) = block(value) }\n\
        \n\
        fun keep(value: Any?) {}\n\
        \n\
        fun lambdas() {\n\
        \x20   maybe().let { keep(it.length) }\n\
        \x20   maybe().let { text -> keep(text.length) }\n\
        \x20   maybe().also { keep(it.length) }\n\
        \x20   listOf(maybe()).forEach { keep(it.length) }\n\
        \x20   keep(listOf(maybe()).map { it.length })\n\
        \x20   Holder(maybe()).use { keep(it.length) }\n\
        \x20   keep(maybe().takeIf { it.length > 0 })\n\
        \x20   maybe().let { val typed: String = it }\n\
        \x20   maybe().let { if (it != null) keep(it.length) }\n\
        \x20   maybe()?.let { keep(it.length) }\n\
        \x20   \"\".let { keep(it.length) }\n\
        }\n";
    let expected = [
        unsafe_receiver("8:24", "String?"),
        unsafe_receiver("9:32", "String?"),
        unsafe_receiver("10:25", "String?"),
        unsafe_receiver("11:36", "String?"),
        unsafe_receiver("12:32", "String?"),
        unsafe_receiver("13:32", "String?"),
        unsafe_receiver("14:27", "String?"),
        mismatch("15:39", "String?", "String"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

#[test]
fn a_lambda_receiver_keeps_the_mark_of_the_value_it_takes() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        \n\
        class Holder<T>(val value: T) { fun use(block: (T) -> Unit) = block(value) }\n\
        \n\
        fun keep(value: Any?) {}\n\
        fun need(value: String) {}\n\
        fun String?.orBlank() = 0\n\
        \n\
        fun receivers(part: String) {\n\
        \x20   maybe().run { keep(length) }\n\
        \x20   maybe().run { keep(this.length) }\n\
        \x20   with(maybe()) { keep(substring(1)) }\n\
        \x20   maybe().apply { keep(length) }\n\
        \x20   maybe().run { need(this) }\n\
        \x20   maybe().run { val typed: String = this }\n\
        \x20   maybe().run { keep(this + part) }\n\
        \x20   maybe().run { keep(this[0]) }\n\
        \x20   maybe().run { keep(part in this) }\n\
        \x20   maybe().run { for (c in this) {} }\n\
        \x20   maybe().run { keep(\"$length\") }\n\
        \x20   maybe().run { keep(::length) }\n\
        \x20   maybe().run here@ { keep(this@here.length) }\n\
        \x20   maybe().run { run { keep(length) } }\n\
        \x20   maybe().run { listOf(part).forEach { keep(length + it.length) } }\n\
        \x20   with(Holder(maybe())) { use { keep(it.length) } }\n\
        \x20   with(maybe()) { keep(orBlank()) }\n\
        \x20   with(maybe()) { if (this != null) keep(this.length) }\n\
        \x20   with(maybe()) { if (this != null) keep(substring(1)) }\n\
        \x20   with(maybe()) { keep(this?.length) }\n\
        \x20   \"\".run { keep(length) }\n\
        }\n";
    let expected = [
        unsafe_receiver("10:24", "String?"),
        unsafe_receiver("11:24", "String?"),
        unsafe_receiver("12:26", "String?"),
        unsafe_receiver("13:26", "String?"),
        mismatch("14:24", "String?", "String"),
        mismatch("15:39", "String?", "String"),
        unsafe_receiver("16:24", "String?"),
        unsafe_receiver("17:24", "String?"),
        unsafe_receiver("18:32", "String?"),
        unsafe_receiver("19:29", "String?"),
        unsafe_receiver("20:26", "String?"),
        unsafe_receiver("21:24", "String?"),
        unsafe_receiver("22:30", "String?"),
        unsafe_receiver("23:30", "String?"),
        unsafe_receiver("24:47", "String?"),
        unsafe_receiver("25:40", "String?"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

#[test]
fn a_possibly_null_value_stays_marked_through_the_calls_that_pass_it_on() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        \n\
        class Box<T>(val value: T)\n\
        \n\
        fun keep(value: Any?) {}\n\
        \n\
        fun passed() {\n\
        \x20   keep(maybe().also { }.length)\n\
        \x20   keep(maybe().apply { }.length)\n\
        \x20   keep(maybe().let { it }.length)\n\
        \x20   keep(maybe().run { this }.length)\n\
        \x20   keep(listOf(maybe()).filter { true }.first().length)\n\
        \x20   listOf(maybe()).filter { true }.forEach { keep(it.length) }\n\
        \x20   listOf(maybe()).map { it }.forEach { keep(it.length) }\n\
        \x20   keep(listOf(\"\").map { maybe() }.first().length)\n\
        \x20   keep(maybe().let<String, Int> { it.length })\n\
        \x20   mapOf(1 to maybe()).forEach { keep(it.value.length) }\n\
        \x20   listOf(Box(maybe())).forEach { keep(it.value.length) }\n\
        \x20   keep(maybe().let { \"\" }.length)\n\
        \x20   keep(maybe().let { it!! }.length)\n\
        \x20   keep(maybe().let { if (it == null) \"\" else it }.length)\n\
        }\n";
    let expected = [
        unsafe_receiver("8:10", "String?"),
        unsafe_receiver("9:10", "String?"),
        unsafe_receiver("10:10", "String?"),
        unsafe_receiver("11:10", "String?"),
        unsafe_receiver("12:10", "String?"),
        unsafe_receiver("13:52", "String?"),
        unsafe_receiver("14:47", "String?"),
        unsafe_receiver("15:10", "String?"),
        unsafe_receiver("16:10", "String?"),
        unsafe_receiver("17:40", "String?"),
        unsafe_receiver("18:41", "String?"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

/// A receiver that is the callee's own type parameter takes a possibly-null value as it is, unless
/// something else gives the parameter a type of its own.
#[test]
fn a_type_parameter_receiver_is_not_reported_where_nothing_else_fixes_it() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        \n\
        fun keep(value: Any?) {}\n\
        val <T : CharSequence> T.strictSize: Int get() = length\n\
        fun <T : Any> T.anyFun() = 0\n\
        fun <T : CharSequence> T.strictFun() = 0\n\
        \n\
        fun selected() {\n\
        \x20   keep(maybe()::strictSize)\n\
        \x20   keep(maybe()::anyFun)\n\
        \x20   keep(maybe()::strictFun)\n\
        \x20   with(maybe()) { strictSize; strictFun(); anyFun() }\n\
        \x20   maybe().run { strictSize; this.strictSize }\n\
        \x20   keep(maybe().anyFun())\n\
        }\n";
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &[]);
}

#[test]
fn a_type_parameter_receiver_is_reported_only_where_it_is_fixed_elsewhere() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        \n\
        class Box<T : Any>(val item: T) { fun T.boxed() = 1 }\n\
        \n\
        fun keep(value: Any?) {}\n\
        fun <T : Any> T.strict() = 0\n\
        fun <T : Any> T.eq(other: T) = 0\n\
        fun <T : Comparable<T>> T.compare(other: T) = 0\n\
        infix fun <T : Any> T.beside(other: String) = 0\n\
        \n\
        fun selected(any: Any) {\n\
        \x20   keep(maybe().strict())\n\
        \x20   keep(maybe().eq(\"a\"))\n\
        \x20   keep(maybe() beside \"a\")\n\
        \x20   keep(maybe().compare(\"a\"))\n\
        \x20   keep(maybe().eq(any))\n\
        \x20   with(Box(\"a\")) { keep(maybe().boxed()) }\n\
        }\n";
    let expected = [
        unsafe_receiver("15:10", "String?"),
        unsafe_receiver("16:10", "String?"),
        unsafe_receiver("17:27", "String?"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

#[test]
fn a_member_of_an_implicit_receiver_and_a_bound_reference_see_the_mark() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        \n\
        class Box<T>(val item: T)\n\
        \n\
        fun keep(value: Any?) {}\n\
        val String?.tag: Int get() = 0\n\
        val String.head: Int get() = 0\n\
        val <T> T.same: T get() = this\n\
        val <T : Any> T.strict: Int get() = 0\n\
        fun <T : CharSequence> T.strictSize() = length\n\
        \n\
        fun selected() {\n\
        \x20   maybe().apply { }.also { keep(it.length) }\n\
        \x20   with(Box(maybe())) { keep(item.length) }\n\
        \x20   with(Box(maybe())) { keep(this.item.length) }\n\
        \x20   with(listOf(maybe())) { keep(get(0).length) }\n\
        \x20   with(listOf(maybe())) { keep(first().length) }\n\
        \x20   with(Box(\"\")) { keep(item.length) }\n\
        \x20   maybe().run { keep(this::length) }\n\
        \x20   keep(maybe()::length)\n\
        \x20   keep(maybe()::class)\n\
        \x20   keep(maybe()::isNullOrEmpty)\n\
        \x20   keep(maybe()::tag)\n\
        \x20   keep(maybe()::head)\n\
        \x20   keep(maybe()::same)\n\
        \x20   maybe().let { keep(it::tag) }\n\
        \x20   keep(maybe().strict)\n\
        \x20   keep(maybe().strictSize())\n\
        }\n";
    let expected = [
        unsafe_receiver("13:35", "String?"),
        unsafe_receiver("14:31", "String?"),
        unsafe_receiver("15:31", "String?"),
        unsafe_receiver("16:34", "String?"),
        unsafe_receiver("17:34", "String?"),
        unsafe_receiver("19:24", "String?"),
        unsafe_receiver("20:10", "String?"),
        unsafe_receiver("24:10", "String?"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

/// A parameter typed by the callee's own type parameter takes a possibly-null value as a receiver
/// does, and a result that parameter returns carries the mark on.
#[test]
fn a_type_parameter_takes_a_possibly_null_value_like_kotlinc() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        \n\
        fun keep(value: Any?) {}\n\
        fun <T : Any> T.selfFun(): T = this\n\
        fun <T : Any> gs(t: T) = 0\n\
        fun <T : Any> List<T>.la(t: T) = 0\n\
        infix fun <T : Any> T.inf(o: T) = 0\n\
        val <T : Any> T.selfProp: T get() = this\n\
        \n\
        fun taken() {\n\
        \x20   keep(gs(maybe()))\n\
        \x20   keep(listOf(\"\").la(maybe()))\n\
        \x20   keep(\"a\" inf maybe())\n\
        \x20   keep(maybe().selfFun())\n\
        \x20   keep(maybe().selfFun().length)\n\
        \x20   keep(maybe().selfFun<String>())\n\
        \x20   keep(gs<String>(maybe()))\n\
        \x20   val z: String = maybe().selfFun()\n\
        \x20   keep(maybe().selfProp)\n\
        \x20   keep(maybe().selfProp.length)\n\
        \x20   val c: String = maybe().selfProp\n\
        \x20   keep(maybe()?.selfProp?.length)\n\
        \x20   keep(maybe()?.selfProp)\n\
        \x20   keep(with(maybe()) { selfProp.length })\n\
        }\n";
    let expected = [
        unsafe_receiver("15:10", "String?"),
        unsafe_receiver("16:10", "String?"),
        mismatch("17:21", "String?", "String"),
        mismatch("18:21", "String?", "String"),
        unsafe_receiver("20:10", "String?"),
        mismatch("21:21", "String?", "String"),
        unsafe_receiver("24:26", "String?"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

/// A local takes the marks of the value it is copied from, a lambda's `this` or parameter
/// included.
#[test]
fn a_local_copied_from_a_lambda_input_keeps_the_mark() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        \n\
        fun keep(value: Any?) {}\n\
        \n\
        fun copied() {\n\
        \x20   keep(maybe().let { x -> val y = x; y }.length)\n\
        \x20   keep(maybe().run { val y = this; y }.length)\n\
        \x20   with(maybe()) { val y = this; keep(y.length) }\n\
        \x20   maybe().let { val y = it; keep(y.length) }\n\
        \x20   maybe().let { var y = it; keep(y.length) }\n\
        \x20   maybe().run { val y = this; val z = y; keep(z.length) }\n\
        \x20   maybe().let { val y = it; y!!; keep(y.length) }\n\
        \x20   \"\".let { val y = it; keep(y.length) }\n\
        }\n";
    let expected = [
        unsafe_receiver("6:10", "String?"),
        unsafe_receiver("7:10", "String?"),
        unsafe_receiver("8:40", "String?"),
        unsafe_receiver("9:36", "String?"),
        unsafe_receiver("10:36", "String?"),
        unsafe_receiver("11:49", "String?"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

#[test]
fn a_destructured_value_keeps_the_mark_of_its_component() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        \n\
        class Box<T>(val item: T) { operator fun component1(): T = item }\n\
        data class Row(val name: String, val size: Int)\n\
        \n\
        fun keep(value: Any?) {}\n\
        \n\
        fun destructured() {\n\
        \x20   listOf(maybe() to 1).forEach { (a, b) -> keep(a.length) }\n\
        \x20   mapOf(1 to maybe()).forEach { (k, v) -> keep(v.length) }\n\
        \x20   for ((k, v) in mapOf(1 to maybe())) keep(v.length)\n\
        \x20   val (p, q) = maybe() to 1\n\
        \x20   keep(p.length)\n\
        \x20   listOf(Box(maybe())).forEach { (a) -> keep(a.length) }\n\
        \x20   val (m) = Box(maybe())\n\
        \x20   val n = m\n\
        \x20   keep(n.length)\n\
        \x20   listOf(Row(\"\", 1)).forEach { (name, size) -> keep(name.length) }\n\
        }\n";
    let expected = [
        unsafe_receiver("9:51", "String?"),
        unsafe_receiver("10:50", "String?"),
        unsafe_receiver("11:46", "String?"),
        unsafe_receiver("13:10", "String?"),
        unsafe_receiver("14:48", "String?"),
        unsafe_receiver("17:10", "String?"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

/// A function value is judged by the inputs of the function type it is passed as, as a lambda's
/// parameters would be marked there.
#[test]
fn a_function_value_that_rejects_a_possibly_null_input_is_reported() {
    let classpath = compile_java(MAYBE_RESULTS);
    let kotlin = "import lib.Source.maybe\n\
        import lib.Source.pick\n\
        \n\
        class M { fun m(s: String) = 1; fun <T : Any> genM(t: T) = 1 }\n\
        class Box<T : Any> { fun m(t: T) = 1 }\n\
        \n\
        fun keep(value: Any?) {}\n\
        fun len(s: String) = s.length\n\
        fun <T : Any> gen2(t: T) = 1\n\
        fun <T : CharSequence> gen3(t: T) = 1\n\
        fun <T> genDnn(t: T & Any) = 1\n\
        fun <T : Any> T.extGen() = 1\n\
        \n\
        fun values(f: (String) -> Int, g: String.() -> Int, open: (String?) -> Int, m: M, b: Box<String>) {\n\
        \x20   keep(maybe().let(f))\n\
        \x20   keep(maybe().run(g))\n\
        \x20   keep(maybe().let(::len))\n\
        \x20   keep(listOf(maybe()).map(f))\n\
        \x20   listOf(maybe()).forEach(::len)\n\
        \x20   keep(maybe().also(::len))\n\
        \x20   keep(maybe().let(fun(s: String) = s.length))\n\
        \x20   keep(maybe().let(open))\n\
        \x20   keep(\"\".let(f))\n\
        \x20   keep(listOf(\"\").map(f))\n\
        \x20   keep(maybe()?.let(m::m))\n\
        \x20   keep(maybe().let(m::m))\n\
        \x20   keep(maybe().let(::gen2))\n\
        \x20   keep(maybe().also(::gen2))\n\
        \x20   keep(maybe().let(::gen3))\n\
        \x20   keep(maybe().let(m::genM))\n\
        \x20   keep(maybe().let(::genDnn))\n\
        \x20   keep(maybe().let(b::m))\n\
        \x20   keep(maybe().let(String::extGen))\n\
        \x20   keep(maybe().let(String::length))\n\
        \x20   keep(with(maybe(), String::length))\n\
        \x20   keep(maybe().runCatching(String::length))\n\
        \x20   listOf(maybe()).takeIf { true }?.forEach(m::m)\n\
        \x20   take(pick<(String) -> Unit>())\n\
        }\n\
        \n\
        fun take(f: (String) -> Unit) {}\n";
    let expected = [
        mismatch("15:22", "(String) -> Int", "(String?) -> Int"),
        mismatch("16:22", "String.() -> Int", "String?.() -> Int"),
        mismatch("17:22", "KFunction1<String, Int>", "(String?) -> Int"),
        mismatch("18:30", "(String) -> Int", "(String?) -> Int"),
        mismatch("19:29", "(String) -> Unit", "(String?) -> Unit"),
        mismatch("20:23", "(String) -> Unit", "(String?) -> Unit"),
        mismatch("21:22", "(String) -> Int", "(String?) -> Int"),
        mismatch("26:22", "KFunction1<String, Int>", "(String?) -> Int"),
        mismatch("32:22", "KFunction1<String, Int>", "(String?) -> Int"),
        mismatch("33:22", "KFunction1<String, Int>", "(String?) -> Int"),
        mismatch("34:22", "KProperty1<String, Int>", "(String?) -> Int"),
        mismatch("35:24", "KProperty1<String, Int>", "String?.() -> Int"),
        mismatch("36:30", "KProperty1<String, Int>", "String?.() -> Int"),
        mismatch("37:46", "(String) -> Unit", "(String?) -> Unit"),
        mismatch("38:10", "((String) -> Unit)?", "(String) -> Unit"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_warns_like_kotlinc(kotlin, &classpath, &[], &expected);
    assert_warns_like_kotlinc(kotlin, &classpath, &["-Xjsr305=ignore"], &[]);
}

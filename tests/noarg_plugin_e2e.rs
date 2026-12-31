//! kotlinc's no-arg compiler plugin, as krusty's native pass.
//!
//! `-Xplugin=noarg-compiler-plugin.jar -P plugin:org.jetbrains.kotlin.noarg:annotation=<fqname>`
//! (or `preset=jpa`) gives every class the annotation matches a zero-argument constructor that
//! delegates to the superclass's and is hidden from Kotlin callers. A class matches through its own
//! annotation, a meta-annotation at any depth, or a supertype. Each fixture is a `box()` program
//! that instantiates the classes reflectively, as a framework does; every class krusty emits must
//! equal the reference compiler's byte for byte, and `box()` must return `OK`.

use super::common;
use super::compiler_plugin_fixture::{assert_same_classes_and_box, plugin_switches, PluginFixture};

const NOARG_ID: &str = "org.jetbrains.kotlin.noarg";

fn noarg_switches(options: &[&str]) -> Vec<String> {
    plugin_switches("noarg-compiler-plugin.jar", NOARG_ID, options)
}

const SAME_MODULE: &str = r#"annotation class NoArg

@NoArg
annotation class Entity

@Entity
annotation class Table

@NoArg
class Direct(val name: String, var count: Int)

@Table
class ViaMeta(val id: Long)

@NoArg
abstract class Base(val tag: String)

class Derived(tag: String, val extra: Int) : Base(tag)

open class Plain

@NoArg
class OfPlain(val p: Int) : Plain()

@NoArg
class SecondaryOnly {
    val made: String
    constructor(made: String) { this.made = made }
}

@NoArg
class HasNoArg(val v: Int) { constructor() : this(7) }

@NoArg
class AllDefaults(val v: Int = 3)

@NoArg
data class Point(val x: Int, val y: Int)

class Holder { @NoArg class Nested(val n: Int) }

@NoArg
open class Opened(val o: Int)

@NoArg
class Closed private constructor(val c: Int)

sealed class Sealed

@NoArg
class OfSealed(val s: Int) : Sealed()

@NoArg
sealed class SealedMatched(val name: String) {
    @NoArg class Child(name: String) : SealedMatched(name)
}

fun tag(): String = "tag"

open class Defaulted(val tag: String = tag(), val n: Int = 4)

@NoArg
class OfDefaulted(val d: Int) : Defaulted()

open class Overloaded @JvmOverloads constructor(val o: Long = 9L)

@NoArg
class OfOverloaded(val v: Int) : Overloaded()

open class SecondaryDefaulted {
    val text: String
    constructor(text: String = tag()) { this.text = text }
}

@NoArg
class OfSecondaryDefaulted(val v: Int) : SecondaryDefaulted()

fun <T : Any> make(type: Class<T>): T = type.getDeclaredConstructor().newInstance()

fun box(): String {
    if (make(Direct::class.java).count != 0) return "direct"
    if (make(ViaMeta::class.java).id != 0L) return "meta"
    if (make(Derived::class.java).extra != 0) return "derived"
    if (make(OfPlain::class.java).p != 0) return "plain"
    if (make(HasNoArg::class.java).v != 7) return "declared"
    if (make(AllDefaults::class.java).v != 3) return "defaults"
    if (make(Point::class.java) != Point(0, 0)) return "data"
    if (make(Holder.Nested::class.java).n != 0) return "nested"
    if (make(Opened::class.java).o != 0) return "opened"
    if (make(Closed::class.java).c != 0) return "closed"
    if (make(OfSealed::class.java).s != 0) return "sealed"
    if (make(SealedMatched.Child::class.java).name != null) return "sealed-matched"
    val defaulted = make(OfDefaulted::class.java)
    if (defaulted.tag != "tag" || defaulted.n != 4) return "defaulted"
    if (make(OfOverloaded::class.java).o != 9L) return "overloaded"
    if (OfSecondaryDefaulted::class.java.declaredConstructors.size != 1) return "secondary-defaulted"
    val secondary: String? = make(SecondaryOnly::class.java).made
    return if (secondary == null) "OK" else "secondary"
}
"#;

/// Direct, meta-annotation and supertype matches; a class whose superclass gets the constructor; a
/// class with only secondary constructors; classes that already declare a constructor callable
/// without arguments and get none; a data class, whose generated members follow the constructor; a
/// nested class; a private primary constructor; a sealed superclass, whose constructor is reached
/// through its marker accessor; primary and `@JvmOverloads` superclass constructors whose
/// parameters all default, called through their defaults constructor; a superclass whose only
/// all-defaulted constructor is a plain secondary one, which gets the subclass none.
#[test]
fn no_arg_constructors_match_kotlinc() {
    let fixture = PluginFixture::new("noarg-same-module");
    let sources = [("Main.kt", SAME_MODULE)];
    let switches = noarg_switches(&["annotation=NoArg"]);
    let stdlib = vec![common::stdlib_jar()];
    let reference = fixture.kotlinc("main", &sources, &[], &switches);
    let krusty = fixture.krusty("main", &sources, &[], &switches);
    assert_same_classes_and_box(&reference, &krusty, &stdlib);
}

const JPA_LIBRARY: &[(&str, &str)] = &[
    (
        "Persistence.kt",
        "package javax.persistence\n\
         annotation class Entity\n\
         annotation class MappedSuperclass\n",
    ),
    (
        "Persistent.kt",
        "package lib\n\
         import javax.persistence.MappedSuperclass\n\
         @MappedSuperclass abstract class Persistent(val id: Long)\n",
    ),
];

const JPA_MAIN: &str = r#"import javax.persistence.Entity
import lib.Persistent

@Entity
class User(id: Long, val name: String) : Persistent(id)

class Admin(id: Long, val level: Int) : Persistent(id)

fun box(): String {
    val user = User::class.java.getDeclaredConstructor().newInstance()
    if (user.id != 0L || user.name != null) return "user"
    val admin = Admin::class.java.getDeclaredConstructor().newInstance()
    return if (admin.level == 0 && User(3, "u").id == 3L) "OK" else "admin"
}
"#;

/// The `jpa` preset through a dependency each compiler builds for itself with the plugin: a
/// subclass matches through its library superclass's annotation and delegates to the no-arg
/// constructor the library generated.
#[test]
fn the_jpa_preset_matches_through_a_dependency() {
    let fixture = PluginFixture::new("noarg-jpa-preset");
    let switches = noarg_switches(&["preset=jpa"]);
    let stdlib = common::stdlib_jar();
    let reference_lib = fixture.kotlinc("lib", JPA_LIBRARY, &[], &switches);
    let krusty_lib = fixture.krusty("lib", JPA_LIBRARY, &[], &switches);
    let sources = [("Main.kt", JPA_MAIN)];
    let reference = fixture.kotlinc("main", &sources, &[reference_lib], &switches);
    let krusty = fixture.krusty(
        "main",
        &sources,
        std::slice::from_ref(&krusty_lib),
        &switches,
    );
    assert_same_classes_and_box(&reference, &krusty, &[stdlib, krusty_lib]);
}

const DEFAULTED_SUPER_LIBRARY: &[(&str, &str)] = &[(
    "Base.kt",
    "package lib\n\
     fun defaultBase(): String = \"base\"\n\
     open class Base(val value: String = defaultBase())\n",
)];

const DEFAULTED_SUPER_MAIN: &str = r#"import lib.Base

annotation class NoArg

@NoArg
class Child(val child: String) : Base()

fun box(): String {
    val made = Child::class.java.getDeclaredConstructor().newInstance()
    return if (made.value == "base") "OK" else "base=${made.value}"
}
"#;

/// A dependency's call shape, not an optional constant payload, says that its constructor has a
/// default. The non-constant call above still gives `Base` the no-argument ABI that `Child` may
/// delegate to.
#[test]
fn a_dependency_superclass_keeps_its_non_constant_constructor_default() {
    let fixture = PluginFixture::new("noarg-dependency-default");
    let reference_lib = fixture.kotlinc("lib", DEFAULTED_SUPER_LIBRARY, &[], &[]);
    let krusty_lib = fixture.krusty("lib", DEFAULTED_SUPER_LIBRARY, &[], &[]);
    let sources = [("Main.kt", DEFAULTED_SUPER_MAIN)];
    let switches = noarg_switches(&["annotation=NoArg"]);
    let reference = fixture.kotlinc("main", &sources, &[reference_lib], &switches);
    let krusty = fixture.krusty(
        "main",
        &sources,
        std::slice::from_ref(&krusty_lib),
        &switches,
    );
    assert_same_classes_and_box(&reference, &krusty, &[common::stdlib_jar(), krusty_lib]);
}

const INITIALIZERS: &str = r#"annotation class NoArg

@NoArg
class WithInitializer(val v: Int) {
    val initialized = 5
}

fun box(): String {
    val made = WithInitializer::class.java.getDeclaredConstructor().newInstance()
    return if (made.initialized == 0) "OK" else "initialized=${made.initialized}"
}
"#;

/// kotlinc 2.4.20 runs initializers only for the exact spelling `invokeInitializers=true` (which
/// krusty refuses as unimplemented); a mixed-case `TRUE` or `True` leaves them out, so krusty
/// compiles those as it compiles `false`.
#[test]
fn mixed_case_invoke_initializers_values_skip_initializers_like_kotlinc() {
    for value in ["TRUE", "True"] {
        let fixture = PluginFixture::new(&format!("noarg-invoke-initializers-{value}"));
        let sources = [("Main.kt", INITIALIZERS)];
        let switches =
            noarg_switches(&["annotation=NoArg", &format!("invokeInitializers={value}")]);
        let stdlib = vec![common::stdlib_jar()];
        let reference = fixture.kotlinc("main", &sources, &[], &switches);
        let krusty = fixture.krusty("main", &sources, &[], &switches);
        assert_same_classes_and_box(&reference, &krusty, &stdlib);
    }
}

const REJECTED: &str = r#"annotation class NoArg

open class NeedsArg(val a: Int)

@NoArg
class Child(val b: Int) : NeedsArg(b)

class Outer { @NoArg inner class In(val c: Int) }

@NoArg
@JvmInline
value class Wrapped(val d: Int)

@NoArg
value class Boxed(val x: Int, val y: Int)
"#;

/// kotlinc's no-arg checker: a matched class whose superclass has no constructor callable without
/// arguments, a matched inner class, and (since 2.5) either value-class shape report errors at
/// the class name.
#[test]
fn the_plugins_errors_match_kotlinc() {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    let jar = super::compiler_plugin_fixture::kotlinc_plugin_jar("noarg-compiler-plugin.jar");
    let shared = [
        format!("-Xplugin={}", jar.display()),
        "-P".to_string(),
        format!("plugin:{NOARG_ID}:annotation=NoArg"),
        "-XXLanguage:+FullValueClasses".to_string(),
        "-Xrender-internal-diagnostic-names".to_string(),
    ];
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Rejected.kt", REJECTED)],
        &[common::stdlib_jar()],
        &shared,
    );
    let render = |errors: Vec<common::CompilerError>| {
        errors
            .into_iter()
            .map(|error| {
                format!(
                    "{}:{}:{}: {}",
                    error.file, error.line, error.column, error.message
                )
            })
            .collect::<Vec<_>>()
    };
    let kotlinc = render(common::compiler_errors(&result.reference_stderr));
    let mut krusty = common::compiler_errors(&result.krusty_stderr);
    krusty.extend(common::compiler_errors(&result.krusty_stdout));
    let krusty = render(krusty);
    assert_ne!(result.reference_code, 0, "kotlinc accepted the fixture");
    assert_ne!(result.krusty_code, 0, "krusty accepted the fixture");
    let mut expected = vec![
        "Rejected.kt:6:7: [NO_NOARG_CONSTRUCTOR_IN_SUPERCLASS] Zero-argument constructor was not found in the superclass.",
        "Rejected.kt:8:34: [NOARG_ON_INNER_CLASS_ERROR] Noarg constructor generation is not possible for inner classes.",
    ];
    if environment_release() >= KotlinVersion::V2_5_0 {
        expected.extend([
            "Rejected.kt:12:13: [NOARG_ON_VALUE_CLASS_ERROR] Noarg constructor generation is not possible for value classes.",
            "Rejected.kt:15:13: [NOARG_ON_VALUE_CLASS_ERROR] Noarg constructor generation is not possible for value classes.",
        ]);
    }
    assert_eq!(kotlinc, expected);
    assert_eq!(
        krusty, kotlinc,
        "krusty: {}{}",
        result.krusty_stdout, result.krusty_stderr
    );
}

/// A `SOURCE`-retained annotation leaves no trace on the library class. What a later module reads
/// is the generated constructor itself, which metadata records as a `HIDDEN`-deprecated one; a
/// hand-written `HIDDEN` constructor counts the same way.
const HIDDEN_SUPER_LIBRARY: &[(&str, &str)] = &[(
    "Base.kt",
    "package lib\n\
     @Retention(AnnotationRetention.SOURCE) annotation class NoArg\n\
     @NoArg abstract class Generated(val x: Int)\n\
     open class Written(val y: Int) {\n\
         @Deprecated(\"binary only\", level = DeprecationLevel.HIDDEN)\n\
         constructor() : this(5)\n\
     }\n\
     open class Overloaded(val z: Int) {\n\
         @Deprecated(\"binary only\", level = DeprecationLevel.HIDDEN)\n\
         @JvmOverloads\n\
         constructor(text: String = \"abc\") : this(text.length)\n\
     }\n\
     open class Visible(val w: Long) {\n\
         @JvmOverloads constructor(a: Int = 7, b: String = \"z\") : this((a + b.length).toLong())\n\
     }\n",
)];

const HIDDEN_SUPER_MAIN: &str = r#"import lib.Generated
import lib.NoArg
import lib.Overloaded
import lib.Visible
import lib.Written

@NoArg
class OfGenerated(x: Int) : Generated(x)

@NoArg
class OfWritten(y: Int) : Written(y)

@NoArg
class OfOverloaded(z: Int) : Overloaded(z)

@NoArg
class OfVisible(w: Long) : Visible(w)

fun box(): String {
    val generated = OfGenerated::class.java.getDeclaredConstructor().newInstance()
    val written = OfWritten::class.java.getDeclaredConstructor().newInstance()
    val overloaded = OfOverloaded::class.java.getDeclaredConstructor().newInstance()
    val visible = OfVisible::class.java.getDeclaredConstructor().newInstance()
    return if (generated.x == 0 && written.y == 5 && overloaded.z == 3 && visible.w == 8L) {
        "OK"
    } else {
        "${generated.x} ${written.y} ${overloaded.z} ${visible.w}"
    }
}
"#;

#[test]
fn a_hidden_superclass_constructor_satisfies_the_plugin_across_modules() {
    let fixture = PluginFixture::new("noarg-hidden-super");
    let switches = noarg_switches(&["annotation=lib.NoArg"]);
    let stdlib = common::stdlib_jar();
    let reference_lib = fixture.kotlinc("lib", HIDDEN_SUPER_LIBRARY, &[], &switches);
    let krusty_lib = fixture.krusty("lib", HIDDEN_SUPER_LIBRARY, &[], &switches);
    let sources = [("Main.kt", HIDDEN_SUPER_MAIN)];
    let reference = fixture.kotlinc("main", &sources, &[reference_lib], &switches);
    let krusty = fixture.krusty(
        "main",
        &sources,
        std::slice::from_ref(&krusty_lib),
        &switches,
    );
    assert_same_classes_and_box(&reference, &krusty, &[stdlib, krusty_lib]);
}

//! A property reference whose RECEIVER is a value class.
//!
//! A value class's members are realized statically over its erased carrier — `Z.getXx-impl(I)I`,
//! and `ExtKt.getXx-IQRRRT4(I)I` for an extension on one. The property-reference class named an
//! ordinary instance accessor instead (`Z.getXx()I`), which is declared nowhere, so every one of
//! these programs failed at its first `get` with a `NoSuchMethodError` — an artifact that could not
//! link, emitted without a diagnostic.
//!
//! A second defect sat beside it: a property whose TYPE is a value class already had its accessor
//! NAME mangled, but a member or top-level property has no written descriptor, so the one the
//! emitter synthesized from the property's semantic type (`()LZ;`) named a method the declaration
//! does not have either — it returns the carrier, `()I`.
//!
//! Each case here is a corpus shape (`codegen/box/inlineClasses/callableReferences/`) reduced to
//! its smallest form, and every emitted body was compared against the reference compiler's.

use super::common;

fn run(source: &str, stem: &str) -> String {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    common::compile_and_run_box(source, stem, &[stdlib], Some(jdk.as_path()))
        .unwrap_or_else(|| panic!("{stem} must compile and run"))
}

/// A MEMBER of a value class: the accessor is `Z.getXx-impl(I)I`, so the reference unboxes its
/// receiver and calls it statically — byte-identical to the reference compiler's
/// `checkcast Z; unbox-impl; invokestatic getXx-impl`.
#[test]
fn a_reference_to_a_member_of_a_value_class_resolves() {
    assert_eq!(
        run(
            "@JvmInline\n\
             value class Z(val x: Int) {\n\
             \x20   val xx get() = x\n\
             }\n\
             \n\
             @JvmInline\n\
             value class S(val x: String) {\n\
             \x20   val xx get() = x\n\
             }\n\
             \n\
             fun box(): String {\n\
             \x20   if ((Z::xx).get(Z(42)) != 42) return \"FAIL1\"\n\
             \x20   if ((S::xx).get(S(\"ab\")) != \"ab\") return \"FAIL2\"\n\
             \x20   if (Z(7)::xx.get() != 7) return \"FAIL3\"\n\
             \x20   return \"OK\"\n\
             }\n",
            "ValueClassMemberRef",
        ),
        "OK"
    );
}

/// Selecting the callable view for an explicit `invoke` must not replace the callable-reference
/// expression's semantic type. The backend still needs that reference identity to materialize its
/// receiver and accessor, for both concrete and substituted value-class carriers.
#[test]
fn a_value_class_property_reference_can_be_invoked_explicitly() {
    assert_eq!(
        run(
            "@JvmInline\n\
             value class Z(val x: Int)\n\
             \n\
             @JvmInline\n\
             value class G<T : Int>(val x: T)\n\
             \n\
             fun box(): String {\n\
             \x20   if (Z::x.invoke(Z(42)) != 42) return \"FAIL1\"\n\
             \x20   if (G<Int>::x.invoke(G(7)) != 7) return \"FAIL2\"\n\
             \x20   return \"OK\"\n\
             }\n",
            "ValueClassPropertyRefInvoke",
        ),
        "OK"
    );
}

/// An EXTENSION on a value class: the accessor is the facade's hash-mangled
/// `getXx-IQRRRT4(I)I`, not `getXx(LZ;)I`. Its receiver is unboxed the same way.
#[test]
fn a_reference_to_an_extension_on_a_value_class_resolves() {
    assert_eq!(
        run(
            "@JvmInline\n\
             value class Z(val x: Int)\n\
             \n\
             val Z.xx get() = x + 1\n\
             \n\
             fun box(): String {\n\
             \x20   if ((Z::xx).get(Z(41)) != 42) return \"FAIL1\"\n\
             \x20   if (Z(1)::xx.get() != 2) return \"FAIL2\"\n\
             \x20   return \"OK\"\n\
             }\n",
            "ValueClassExtensionRef",
        ),
        "OK"
    );
}

/// The value class's own UNDERLYING property is the exception: reading it is the unbox. Like
/// kotlinc's, a reference to it reads the box with `unbox-impl` (and reports `getX()I` to
/// reflection); it is never a static realization — that named `Z.getX-impl(I)I`, which does not
/// exist.
///
/// Which property that is, is the DECLARATION's storage position — a value class's sole field —
/// and not a spelling: `x` here names the underlying property of `Z` and of `S`, and would equally
/// name an ordinary member of an unrelated class. The three reference bodies are pinned in full,
/// because a run alone cannot tell a correct realization from a lucky one.
#[test]
fn a_reference_to_a_value_classs_underlying_property_resolves() {
    let source = "@JvmInline\n\
                  value class Z(val x: Int)\n\
                  \n\
                  @JvmInline\n\
                  value class S(val x: String)\n\
                  \n\
                  fun box(): String {\n\
                  \x20   if ((Z::x).get(Z(42)) != 42) return \"FAIL1\"\n\
                  \x20   if ((S::x).get(S(\"ab\")) != \"ab\") return \"FAIL2\"\n\
                  \x20   if (Z(7)::x.get() != 7) return \"FAIL3\"\n\
                  \x20   return \"OK\"\n\
                  }\n";
    assert_eq!(run(source, "ValueClassUnderlyingRef"), "OK");

    let dump = krusty_dump("ValueClassUnderlyingRefDump", source);
    assert_eq!(
        emitted_classes(&dump),
        vec![
            "S".to_string(),
            "ValueClassUnderlyingRefDumpKt".to_string(),
            "ValueClassUnderlyingRefDumpKt$box$1".to_string(),
            "ValueClassUnderlyingRefDumpKt$box$2".to_string(),
            "ValueClassUnderlyingRefDumpKt$box$3".to_string(),
            "Z".to_string(),
        ],
        "one reference class per `::x`, and nothing else",
    );
    assert_eq!(
        reference_get(&dump, "ValueClassUnderlyingRefDumpKt$box$1"),
        vec![
            "aload_1".to_string(),
            "checkcast class Z".to_string(),
            "invokevirtual Method Z.\"unbox-impl\":()I".to_string(),
            "invokestatic Method java/lang/Integer.valueOf:(I)Ljava/lang/Integer;".to_string(),
            "areturn".to_string(),
        ],
        "`Z::x` unboxes the box, never calls a static `getX-impl`",
    );
    assert_eq!(
        reference_get(&dump, "ValueClassUnderlyingRefDumpKt$box$2"),
        vec![
            "aload_1".to_string(),
            "checkcast class S".to_string(),
            "invokevirtual Method S.\"unbox-impl\":()Ljava/lang/String;".to_string(),
            "areturn".to_string(),
        ],
        "the same for a REFERENCE carrier, whose box needs no valueOf",
    );
    assert_eq!(
        reference_get(&dump, "ValueClassUnderlyingRefDumpKt$box$3"),
        vec![
            "aload_0".to_string(),
            // kotlinc names the inherited field through the carrier itself.
            "getfield Field receiver:Ljava/lang/Object;".to_string(),
            "checkcast class Z".to_string(),
            "invokevirtual Method Z.\"unbox-impl\":()I".to_string(),
            "invokestatic Method java/lang/Integer.valueOf:(I)Ljava/lang/Integer;".to_string(),
            "areturn".to_string(),
        ],
        "and a BOUND reference reads its captured receiver the same way",
    );
}

/// A real dependency provider publishes both sides of the declaration contract: the exact
/// value-class-mangled accessor selected from metadata and the identity of the value class's
/// underlying property. Neither may be reconstructed from the consumer's `signal`/`payload`
/// spelling.
#[test]
fn dependency_value_class_property_references_follow_provider_declarations() {
    let library = "package fixture\n\
                   @JvmInline\n\
                   value class Vessel(val payload: Int) {\n\
                   \x20   val signal: Int get() = payload + 1\n\
                   }\n";
    let consumer = "import fixture.Vessel\n\
                    fun box(): String {\n\
                    \x20   val value = Vessel(41)\n\
                    \x20   if ((Vessel::signal).get(value) != 42) return \"FAIL renamed\"\n\
                    \x20   if ((Vessel::payload).get(value) != 41) return \"FAIL underlying\"\n\
                    \x20   return \"OK\"\n\
                    }\n";
    let output = common::expect_box_run_against_kotlinc(library, consumer)
        .expect("reference compiler and JVM toolchain are required for dependency realization");
    assert_eq!(output, "OK");
}

/// A property whose TYPE is a value class: its accessor exchanges the CARRIER (`C.getZ-a_XrcN0()I`,
/// `C.setZ-IQRRRT4(I)V`), which the synthesized descriptor has to say — it used to claim `()LZ;`.
#[test]
fn a_reference_to_a_value_class_typed_member_resolves() {
    assert_eq!(
        run(
            "@JvmInline\n\
             value class Z(val x: Int)\n\
             \n\
             class C(var z: Z)\n\
             \n\
             fun box(): String {\n\
             \x20   val ref = C::z\n\
             \x20   val c = C(Z(42))\n\
             \x20   if (ref.get(c).x != 42) return \"FAIL1\"\n\
             \x20   ref.set(c, Z(1234))\n\
             \x20   if (ref.get(c).x != 1234) return \"FAIL2\"\n\
             \x20   if (c::z.get().x != 1234) return \"FAIL3\"\n\
             \x20   return \"OK\"\n\
             }\n",
            "ValueClassTypedMemberRef",
        ),
        "OK"
    );
}

/// A TOP-LEVEL property of value-class type stays on the BOXED convention here, because its
/// backing field and accessors do (unlike the reference compiler's, which erase them — a separate
/// declaration-side item). Mangling the reference's accessor while the declaration kept its plain
/// name is what made this shape unlinkable, so the reference must stay on the same convention as
/// the declaration it calls.
#[test]
fn a_reference_to_a_value_class_typed_top_level_property_resolves() {
    assert_eq!(
        run(
            "@JvmInline\n\
             value class Z(val x: Int)\n\
             \n\
             var topLevel: Z = Z(0)\n\
             val readOnly: Z = Z(9)\n\
             \n\
             fun box(): String {\n\
             \x20   val ref = ::topLevel\n\
             \x20   ref.set(Z(42))\n\
             \x20   if (ref.get().x != 42) return \"FAIL1\"\n\
             \x20   if ((::readOnly).get().x != 9) return \"FAIL2\"\n\
             \x20   return \"OK\"\n\
             }\n",
            "ValueClassTopLevelRef",
        ),
        "OK"
    );

    // The DECLARATION surface, compared against the reference compiler rather than pinned. A
    // top-level property of value-class type is realized over the CARRIER — `private static int`,
    // `getTopLevel()I`, `setTopLevel-<hash>(int)` — and the reference follows the declaration it
    // calls. Keeping it boxed here is what made the mangled reference name a method nothing had.
    let source = "@JvmInline\n\
                  value class Z(val x: Int)\n\
                  \n\
                  var topLevel: Z = Z(0)\n\
                  val readOnly: Z = Z(9)\n\
                  \n\
                  fun read(z: Z = topLevel) = z.x\n";
    let ours = krusty_dump("ValueClassTopLevelDecl", source);
    let reference = kotlinc_dump(
        "ValueClassTopLevelDeclRef",
        source,
        "ValueClassTopLevelDeclRefKt",
    );
    assert_eq!(
        emitted_classes(&ours),
        vec!["ValueClassTopLevelDeclKt".to_string(), "Z".to_string(),],
        "the whole artifact set, so an extra or missing class shows here"
    );
    let ours_facade = ours
        .get("ValueClassTopLevelDeclKt")
        .expect("krusty emits the facade");
    assert_eq!(
        method_headers(ours_facade),
        method_headers(&reference),
        "the facade's COMPLETE method surface is kotlinc's"
    );
    assert_eq!(
        method_headers(&reference),
        vec![
            "public static final int getReadOnly()".to_string(),
            "public static final int getTopLevel()".to_string(),
            "public static final int read-IQRRRT4(int)".to_string(),
            "public static final void setTopLevel-IQRRRT4(int)".to_string(),
            "public static int read-IQRRRT4$default(int, int, java.lang.Object)".to_string(),
        ],
        "spelled out in full, so a reference change is visible here"
    );

    // The STORAGE those accessors read, and one reader of it. The field descriptor is the decision
    // the accessor names follow, and a defaulted parameter is the reader that exposes a disagreement
    // between the two: while the declaration said `LZ;` and the field said `I`, the default-argument
    // path boxed the carrier back into an `Integer` and cast it to `Z`.
    assert_eq!(
        field_lines(ours_facade),
        field_lines(&reference),
        "the top-level storage is kotlinc's"
    );
    assert_eq!(
        field_lines(&reference),
        vec![
            "private static int topLevel".to_string(),
            "private static final int readOnly".to_string(),
        ],
        "spelled out, so a storage change is visible here"
    );
    assert_eq!(
        method_body(ours_facade, "read-IQRRRT4$default"),
        method_body(&reference, "read-IQRRRT4$default"),
        "a defaulted read of the property exchanges the carrier, as kotlinc's does"
    );
}

/// The field declarations of one `javap -p -c` dump, in order.
fn field_lines(dump: &str) -> Vec<String> {
    dump.lines()
        .map(str::trim)
        .filter(|line| line.ends_with(';') && !line.contains('(') && !line.contains('='))
        .filter(|line| line.starts_with("private ") || line.starts_with("public "))
        .map(|line| line.trim_end_matches(';').to_string())
        .collect()
}

/// The instruction mnemonics + operands of one method of a `javap -c` dump, constant-pool indices
/// dropped so two compilers' bodies compare by what they do.
fn method_body(dump: &str, name: &str) -> Vec<String> {
    let mut body = Vec::new();
    let mut inside = false;
    for line in dump.lines() {
        let trimmed = line.trim();
        let instruction_index = trimmed
            .split_once(": ")
            .is_some_and(|(index, _)| index.parse::<u32>().is_ok());
        if trimmed.ends_with(';') && !instruction_index {
            // Every declaration in the dump ends the previous one's body, `static {};` included.
            inside = trimmed.contains(name);
            continue;
        }
        if !inside || !instruction_index {
            continue;
        }
        let (index, rest) = trimmed.split_once(": ").expect("an indexed instruction");
        let instruction = rest.split_whitespace().next().unwrap_or_default();
        let operand = rest
            .split_once("// ")
            .map(|(_, comment)| comment.trim().to_string())
            .or_else(|| {
                rest.split_once(char::is_whitespace)
                    .map(|(_, operand)| operand.trim().to_string())
                    .filter(|operand| !operand.is_empty())
            })
            .unwrap_or_default();
        body.push(
            format!("{index}: {instruction} {operand}")
                .trim_end()
                .to_string(),
        );
    }
    assert!(!body.is_empty(), "no body for {name}");
    body
}

/// `javap -c` of every class krusty emits for one source, keyed by internal name.
fn krusty_dump(stem: &str, source: &str) -> std::collections::BTreeMap<String, String> {
    let dir = common::scratch_dir().expect("scratch dir");
    let out = dir.join(format!("{stem}-out"));
    std::fs::create_dir_all(&out).expect("output dir");
    let classes = common::compile_in_process_metadata_cp(source, stem, &[common::stdlib_jar()])
        .unwrap_or_else(|| panic!("{stem}: krusty failed to compile"));
    let mut names = Vec::new();
    for (name, bytes) in &classes {
        let path = out.join(format!("{name}.class"));
        std::fs::create_dir_all(path.parent().expect("class parent")).expect("class dir");
        std::fs::write(&path, bytes).expect("write class");
        names.push(name.clone());
    }
    names
        .into_iter()
        .map(|name| {
            let text = common::javap(&["-p", "-c", "-cp", &out.to_string_lossy(), &name])
                .unwrap_or_else(|| panic!("{stem}: javap failed for {name}"));
            (name, text)
        })
        .collect()
}

/// The same dump from the REFERENCE compiler, so a declaration ABI can be compared rather than
/// pinned: `javap -p` of one class it produced.
fn kotlinc_dump(stem: &str, source: &str, class: &str) -> String {
    let dir = common::scratch_dir().expect("scratch dir");
    let out = dir.join(format!("{stem}-ref"));
    std::fs::create_dir_all(&out).expect("reference dir");
    let source_path = dir.join(format!("{stem}.kt"));
    std::fs::write(&source_path, source).expect("write source");
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        out.to_string_lossy().into_owned(),
        source_path.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc unavailable under the test harness");
    assert_eq!(code, 0, "{stem}: kotlinc failed: {stderr}");
    common::javap(&["-p", "-c", "-cp", &out.to_string_lossy(), class])
        .unwrap_or_else(|| panic!("{stem}: javap failed for {class}"))
}

/// EVERY method header of a dumped class, normalised to `<flags> <name>(<params>)` and sorted.
///
/// Complete, because a filtered surface cannot say whether a method the reference must name
/// stopped being emitted, or one it must not name appeared beside it. Sorted, because the two
/// compilers lay a class's methods out in different orders and that order is not what any test
/// here is about — a name, a descriptor or a count changing still shows.
fn method_headers(dump: &str) -> Vec<String> {
    let mut headers: Vec<String> = dump
        .lines()
        .map(str::trim)
        // A disassembled instruction can end in `);` too — `// Method "box-impl":(I)LZ;` — and
        // reading one as a declaration silently padded every ledger below with call sites.
        .filter(|line| !is_disassembled_instruction(line))
        .filter(|line| line.ends_with(");"))
        .map(|line| line.trim_end_matches(';').to_string())
        .collect();
    headers.sort();
    headers
}

/// A `javap -c` body line: `<offset>: <mnemonic> …`.
fn is_disassembled_instruction(line: &str) -> bool {
    line.split_once(": ")
        .is_some_and(|(offset, _)| offset.parse::<u32>().is_ok())
}

/// Every class krusty emitted for one source, in name order.
///
/// Pinning this is what makes the per-reference assertions a complete account: a reference class
/// that stopped being emitted, or an extra one that appeared, changes this list first.
fn emitted_classes(dump: &std::collections::BTreeMap<String, String>) -> Vec<String> {
    dump.keys().cloned().collect()
}

/// The instructions of the `get` override of ONE NAMED reference class.
///
/// The class is named, not searched for: selecting it by "the body that starts like this and
/// mentions that" made the assertion its own filter — a body that stopped calling what it should
/// would simply have selected a different class, or none, instead of failing on its contents.
fn reference_get(dump: &std::collections::BTreeMap<String, String>, class: &str) -> Vec<String> {
    let text = dump
        .get(class)
        .unwrap_or_else(|| panic!("{class} is one of the emitted classes"));
    let mut body = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("public java.lang.Object get(") {
            inside = true;
            body.clear();
            continue;
        }
        if !inside {
            continue;
        }
        let Some((offset, rest)) = trimmed.split_once(": ") else {
            if trimmed.is_empty() {
                inside = false;
            }
            continue;
        };
        if !offset.chars().all(|c| c.is_ascii_digit()) || offset.is_empty() {
            continue;
        }
        let row = match rest.split_once("// ") {
            Some((code, comment)) => format!(
                "{} {}",
                code.split_whitespace().next().unwrap_or(""),
                comment.trim()
            ),
            None => rest.split_whitespace().collect::<Vec<_>>().join(" "),
        };
        body.push(row);
    }
    assert!(!body.is_empty(), "{class} overrides get");
    body
}

/// The `access$…` bridge a reference to a private value-class member calls is built as an IR
/// function, so its instructions, line table and parameter locals come from the expression codegen
/// rather than a writer of its own. The whole class is compared with kotlinc, bridge included.
#[test]
fn the_access_bridge_of_a_private_value_class_member_matches_kotlinc() {
    let source = "@JvmInline\n\
                  value class Z(val x: Int) {\n\
                  \x20   private val xx get() = x + 1\n\
                  \x20   private fun twice(a: Long, b: String): String = b + a + x\n\
                  \x20   private fun nothing(a: Int) {}\n\
                  \x20   fun bound(): Int = (this::xx).get()\n\
                  \x20   fun call(): String = (this::twice).invoke(1L, \"s\")\n\
                  \x20   fun none(): Unit = (this::nothing).invoke(3)\n\
                  }\n";
    common::assert_class_code_matches_kotlinc("ValueClassAccessBridge", source, "Z");
}

/// Two value classes over one carrier each reference a private accessor of the same name, so each
/// gets an `access$getXx-impl(I)I` bridge. They belong to their classes, not to the file facade.
#[test]
fn access_bridges_of_two_value_classes_stay_on_their_classes() {
    let source = "@JvmInline\n\
                  value class A(val x: Int) {\n\
                  \x20   private val xx get() = x + 1\n\
                  \x20   fun bound(): Int = (this::xx).get()\n\
                  }\n\
                  @JvmInline\n\
                  value class B(val x: Int) {\n\
                  \x20   private val xx get() = x + 2\n\
                  \x20   fun bound(): Int = (this::xx).get()\n\
                  }\n\
                  fun box(): String = if (A(1).bound() == 2 && B(1).bound() == 3) \"OK\" else \"FAIL\"\n";
    assert_eq!(run(source, "TwoValueClassBridges"), "OK");
    common::assert_class_code_matches_kotlinc(
        "TwoValueClassBridges",
        source,
        "TwoValueClassBridgesKt",
    );
}

/// A PRIVATE member of a value class, bound and unbound. The reference's accessor is selected as a
/// private-access one, and `ext_facade` is `Some` for that as well as for an extension — so reading
/// it as "this is an extension" rebuilt the hash-mangled `getXx-IQRRRT4(I)I` for a member whose
/// declaration is `getXx-impl(I)I`, and the program failed at its first `get`:
///
/// ```text
/// NoSuchMethodError: 'int Z.getXx-IQRRRT4(int)'
/// ```
///
/// The role the reference RECORDED decides it now. The ledger is asserted because a run alone
/// cannot tell a correct static realization from a lucky one.
#[test]
fn a_reference_to_a_private_member_of_a_value_class_resolves() {
    let source = "@JvmInline\n\
                  value class Z(val x: Int) {\n\
                  \x20   private val xx get() = x + 1\n\
                  \x20   fun bound(): Int = (this::xx).get()\n\
                  \x20   fun unbound(): Int = (Z::xx).get(Z(9))\n\
                  }\n\
                  class Ord(private val p: Int) {\n\
                  \x20   fun bound(): Int = (this::p).get()\n\
                  }\n\
                  fun box(): String {\n\
                  \x20   if (Z(41).bound() != 42) return \"FAIL1\"\n\
                  \x20   if (Z(0).unbound() != 10) return \"FAIL2\"\n\
                  \x20   if (Ord(5).bound() != 5) return \"FAIL3\"\n\
                  \x20   return \"OK\"\n\
                  }\n";
    assert_eq!(run(source, "PrivateValueClassRef"), "OK");

    let dump = krusty_dump("PrivateValueClassRefDump", source);
    // The whole artifact set. Three property references are synthesized here — `this::xx` and
    // `Z::xx` inside the value class, `this::p` inside the ordinary one — and each is asserted
    // below by NAME, so a reference that stopped being emitted fails here rather than quietly
    // taking another one's assertion.
    assert_eq!(
        emitted_classes(&dump),
        vec![
            "Ord".to_string(),
            "Ord$bound$1".to_string(),
            "PrivateValueClassRefDumpKt".to_string(),
            "Z".to_string(),
            "Z$bound$1".to_string(),
            "Z$unbound$1".to_string(),
        ],
    );
    // The DECLARATION side, compared rather than pinned. kotlinc keeps a private member's accessor
    // private and publishes a synthetic bridge beside it; krusty used to publish the accessor
    // itself, so the reference linked only because the declaration was wrong. `Z`'s COMPLETE
    // method surface is compared, so neither half can drift alone and nothing can appear beside
    // the accessor unnoticed.
    let reference_z = kotlinc_dump("PrivateValueClassRefRef", source, "Z");
    assert_eq!(
        method_headers(dump.get("Z").expect("krusty emits Z")),
        method_headers(&reference_z),
        "Z's whole method surface is kotlinc's"
    );
    assert_eq!(
        method_headers(&reference_z),
        vec![
            "private Z(int)".to_string(),
            "private static final int getXx-impl(int)".to_string(),
            "public boolean equals(java.lang.Object)".to_string(),
            "public final int getX()".to_string(),
            "public final int unbox-impl()".to_string(),
            "public int hashCode()".to_string(),
            "public java.lang.String toString()".to_string(),
            "public static boolean equals-impl(int, java.lang.Object)".to_string(),
            "public static final Z box-impl(int)".to_string(),
            "public static final boolean equals-impl0(int, int)".to_string(),
            "public static final int access$getXx-impl(int)".to_string(),
            "public static final int bound-impl(int)".to_string(),
            "public static final int unbound-impl(int)".to_string(),
            "public static int constructor-impl(int)".to_string(),
            "public static int hashCode-impl(int)".to_string(),
            "public static java.lang.String toString-impl(int)".to_string(),
        ],
        "spelled out in full, so a reference change is visible here"
    );
    assert_eq!(
        reference_get(&dump, "Z$bound$1"),
        vec![
            "aload_0".to_string(),
            // kotlinc names the inherited field through the carrier itself.
            "getfield Field receiver:Ljava/lang/Object;".to_string(),
            "checkcast class Z".to_string(),
            "invokevirtual Method Z.\"unbox-impl\":()I".to_string(),
            "invokestatic Method Z.\"access$getXx-impl\":(I)I".to_string(),
            "invokestatic Method java/lang/Integer.valueOf:(I)Ljava/lang/Integer;".to_string(),
            "areturn".to_string(),
        ],
        "bound private value-class reference"
    );
    assert_eq!(
        reference_get(&dump, "Z$unbound$1"),
        vec![
            "aload_1".to_string(),
            "checkcast class Z".to_string(),
            "invokevirtual Method Z.\"unbox-impl\":()I".to_string(),
            "invokestatic Method Z.\"access$getXx-impl\":(I)I".to_string(),
            "invokestatic Method java/lang/Integer.valueOf:(I)Ljava/lang/Integer;".to_string(),
            "areturn".to_string(),
        ],
        "unbound private value-class reference"
    );
    // An ORDINARY class's private member keeps the `access$…$p` bridge it already had: the role is
    // recorded, not inferred, so naming the access-bridge case did not disturb it.
    assert_eq!(
        reference_get(&dump, "Ord$bound$1"),
        vec![
            "aload_0".to_string(),
            // kotlinc names the inherited field through the carrier itself.
            "getfield Field receiver:Ljava/lang/Object;".to_string(),
            "checkcast class Ord".to_string(),
            "invokestatic Method Ord.access$getP$p:(LOrd;)I".to_string(),
            "invokestatic Method java/lang/Integer.valueOf:(I)Ljava/lang/Integer;".to_string(),
            "areturn".to_string(),
        ],
        "an ordinary class's private reference is unchanged"
    );
}

/// Whether a facade-owned property of value-class type is realized over the carrier is decided by
/// the ERASURE that actually happens, not by stripping nullability off the declared type.
///
/// `Z?` over a scalar carrier stays the boxed `LZ;` — a primitive cannot carry null — while `S?`
/// over a reference carrier erases to that reference, which carries null itself. Null-stripping
/// answered "carrier" for both, so a read of the boxed field reported an unboxed value and the
/// default-argument path unboxed something nothing had boxed.
#[test]
fn a_nullable_value_class_property_is_realized_like_kotlincs() {
    let source = "@JvmInline\n\
                  value class Crate(val count: Int)\n\
                  \n\
                  @JvmInline\n\
                  value class Label(val text: String)\n\
                  \n\
                  var nullableScalar: Crate? = null\n\
                  var nonNullScalar: Crate = Crate(1)\n\
                  var nullableReference: Label? = null\n\
                  var nonNullReference: Label = Label(\"x\")\n\
                  \n\
                  fun readScalar(value: Crate? = nullableScalar) = value?.count ?: 0\n\
                  fun readReference(value: Label? = nullableReference) = value?.text ?: \"\"\n";
    let ours = krusty_dump("NullableValueClassDecl", source);
    let reference = kotlinc_dump(
        "NullableValueClassDeclRef",
        source,
        "NullableValueClassDeclRefKt",
    );
    assert_eq!(
        emitted_classes(&ours),
        vec![
            "Crate".to_string(),
            "Label".to_string(),
            "NullableValueClassDeclKt".to_string(),
        ],
        "the whole artifact set, so an extra or missing class shows here"
    );
    let facade = ours
        .get("NullableValueClassDeclKt")
        .expect("krusty emits the facade");
    assert_eq!(
        method_headers(facade),
        method_headers(&reference),
        "the facade's COMPLETE method surface is kotlinc's"
    );
    assert_eq!(
        method_headers(&reference),
        vec![
            "public static final Crate getNullableScalar()".to_string(),
            "public static final int getNonNullScalar()".to_string(),
            "public static final int readScalar-r2IY7fI(Crate)".to_string(),
            "public static final java.lang.String getNonNullReference()".to_string(),
            "public static final java.lang.String getNullableReference()".to_string(),
            "public static final java.lang.String readReference-JN_5DKc(java.lang.String)"
                .to_string(),
            "public static final void setNonNullReference-tTogt1o(java.lang.String)".to_string(),
            "public static final void setNonNullScalar-7VWGoa4(int)".to_string(),
            "public static final void setNullableReference-JN_5DKc(java.lang.String)".to_string(),
            "public static final void setNullableScalar-r2IY7fI(Crate)".to_string(),
            "public static int readScalar-r2IY7fI$default(Crate, int, java.lang.Object)"
                .to_string(),
            "public static java.lang.String readReference-JN_5DKc$default(java.lang.String, int, java.lang.Object)"
                .to_string(),
        ],
        "spelled out in full, so a change in the reference compiler is visible here"
    );
    assert_eq!(
        field_lines(facade),
        field_lines(&reference),
        "the storage is kotlinc's"
    );
    assert_eq!(
        field_lines(&reference),
        vec![
            "private static Crate nullableScalar".to_string(),
            "private static int nonNullScalar".to_string(),
            "private static java.lang.String nullableReference".to_string(),
            "private static java.lang.String nonNullReference".to_string(),
        ],
        "a nullable SCALAR carrier stays boxed; a nullable REFERENCE carrier does not",
    );

    // The reference side follows the same decision, and the program runs.
    assert_eq!(
        run(
            "@JvmInline\n\
             value class Crate(val count: Int)\n\
             \n\
             @JvmInline\n\
             value class Label(val text: String)\n\
             \n\
             var nullableScalar: Crate? = null\n\
             var nullableReference: Label? = null\n\
             \n\
             fun box(): String {\n\
             \x20   val scalar = ::nullableScalar\n\
             \x20   scalar.set(Crate(42))\n\
             \x20   if (scalar.get()?.count != 42) return \"FAIL1\"\n\
             \x20   scalar.set(null)\n\
             \x20   if (scalar.get() != null) return \"FAIL2\"\n\
             \x20   val label = ::nullableReference\n\
             \x20   label.set(Label(\"held\"))\n\
             \x20   if (label.get()?.text != \"held\") return \"FAIL3\"\n\
             \x20   label.set(null)\n\
             \x20   if (label.get() != null) return \"FAIL4\"\n\
             \x20   return \"OK\"\n\
             }\n",
            "NullableValueClassRef",
        ),
        "OK"
    );
}

/// A reference to a value class's underlying property, against kotlinc.
///
/// The underlying property is the carrier, so kotlinc's reference reads it from the box with
/// `unbox-impl`, whatever the property's visibility, and reports the property's own getter
/// (`getX()I`) to reflection. krusty called the box's `getX()` for a public property and, for a
/// private one, gave the value class an `access$getX$p` bridge and called that.
const STORAGE_REFERENCES: &str = include_str!("box_regressions/underlyingPropertyReferencesRun.kt");

#[test]
fn underlying_property_references_read_through_unbox_impl() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassStorageReference",
        &common::portable_sources::for_jvm(STORAGE_REFERENCES),
        &[
            "Z",
            "S",
            "P",
            "Z$Companion$xref$1",
            "S$Companion$sref$1",
            "P$yref$1",
        ],
    );
}

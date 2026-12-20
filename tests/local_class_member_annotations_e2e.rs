//! Annotations on the members of a local class and of an anonymous object. Those classifiers are
//! checked with the body that declares them, so their declaration metadata comes from that body's
//! checked result; a separate bodyless pass would see no checked application at all.
use super::common;

const SOURCE: &str = "abstract class Source { abstract fun get(): String }\n\
fun anonymous(): String {\n\
    val source = object : Source() {\n\
        @Deprecated(\"anonymous\")\n\
        override fun get(): String = \"O\"\n\
    }\n\
    val kept = source.javaClass.getMethod(\"get\").isAnnotationPresent(Deprecated::class.java)\n\
    return if (kept) source.get() else \"lost\"\n\
}\n\
fun local(): String {\n\
    class Local {\n\
        @Suppress(\"UNUSED\")\n\
        val value: String = \"K\"\n\
        @Deprecated(\"member\")\n\
        fun get(): String = value\n\
    }\n\
    val kept = Local::class.java.getMethod(\"get\").isAnnotationPresent(Deprecated::class.java)\n\
    return if (kept) Local().get() else \"lost\"\n\
}\n\
fun box(): String = anonymous() + local()\n";

#[test]
fn local_and_anonymous_class_members_keep_their_annotations() {
    common::expect_box_same_as_kotlinc(SOURCE, "LocalClassMemberAnnotations");
}

fn non_metadata_class_annotations(
    bytes: &[u8],
) -> (Vec<String>, std::collections::BTreeMap<String, Vec<String>>) {
    let parsed = krusty::jvm::classreader::parse_class(bytes).expect("readable class");
    let class_anns = parsed
        .annotations
        .iter()
        .filter(|ann| {
            !matches!(
                ann.annotation.render().as_str(),
                "kotlin/Metadata" | "kotlin/jvm/internal/SourceDebugExtension"
            )
        })
        .map(|ann| format!("{}({:?})", ann.annotation.render(), ann.arguments))
        .collect::<Vec<_>>();
    let method_anns = parsed
        .methods
        .iter()
        .filter(|method| !method.annotation_applications.is_empty())
        .map(|method| {
            let sig = format!("{}{}", method.name, method.descriptor);
            let apps = method
                .annotation_applications
                .iter()
                .map(|(ret, ann)| {
                    format!("{ret:?}:{}({:?})", ann.annotation.render(), ann.arguments)
                })
                .collect::<Vec<_>>();
            (sig, apps)
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    (class_anns, method_anns)
}

#[test]
fn annotated_anonymous_objects_in_inline_match_kotlinc() {
    const SRC: &str = include_str!("box_regressions/annotatedAnonymousObjectInInline.kt");
    common::expect_box_same_as_kotlinc(SRC, "AnnotatedAnonymousObjectInInline");

    let classes =
        common::classes_against_kotlinc_module(&[("AnnotatedAnonymousObjectInInline.kt", SRC)]);
    let mut checked_classes = 0usize;
    for (name, ref_bytes) in &classes.reference {
        if name.contains("$inlined$") {
            continue;
        }
        let ref_anns = non_metadata_class_annotations(ref_bytes);
        if ref_anns.0.is_empty() && ref_anns.1.is_empty() {
            continue;
        }
        let krusty_bytes = classes
            .krusty
            .get(name)
            .unwrap_or_else(|| panic!("krusty missing class {name}"));
        assert_eq!(
            non_metadata_class_annotations(krusty_bytes),
            ref_anns,
            "{name}: class/method annotations must match kotlinc"
        );
        checked_classes += 1;
    }
    assert!(
        checked_classes >= 5,
        "expected at least 5 annotated inline-owned classes, saw {checked_classes}"
    );
}

#[test]
fn capturing_anonymous_object_in_member_inline_keeps_annotations_and_runs_like_kotlinc() {
    const SRC: &str = r#"
@Retention(AnnotationRetention.RUNTIME)
annotation class RtAnn(val tag: String)

interface Provider {
    fun read(): Int
}

class CapturingHost(val delta: Int) {
    inline fun make(scale: Int): Provider = object : Provider {
        @RtAnn("captured")
        override fun read(): Int = (delta + scale) * 2
    }
}

fun box(): String {
    val provider = CapturingHost(4).make(5)
    val ann = provider.javaClass.getMethod("read").getAnnotation(RtAnn::class.java)
    if (ann?.tag != "captured") return "fail-ann:${ann?.tag}"
    val result = provider.read()
    return if (result == 18) "OK" else "fail:$result"
}
"#;
    common::expect_box_same_as_kotlinc(SRC, "CapturingAnonymousObjectInInline");
    let classes =
        common::classes_against_kotlinc_module(&[("CapturingAnonymousObjectInInline.kt", SRC)]);
    for (name, ref_bytes) in &classes.reference {
        let ref_anns = non_metadata_class_annotations(ref_bytes);
        if !ref_anns.1.is_empty() {
            let krusty_bytes = classes
                .krusty
                .get(name)
                .unwrap_or_else(|| panic!("krusty missing class {name}"));
            assert_eq!(
                non_metadata_class_annotations(krusty_bytes),
                ref_anns,
                "{name}"
            );
        }
    }
}

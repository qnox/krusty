use super::*;

#[test]
fn signature_defaults_finalize_local_default_containers_inside_members() {
    let inputs = [SourceInput::kotlin(
        "inline fun <T> eval(block: () -> T): T = block()\n\
         interface Tag { fun tag(a: Int = 1): Int }\n\
         enum class EnumHost(val t: Tag) {\n\
             ENTRY(object : Tag {\n\
                 override fun tag(a: Int) = a + 10\n\
                 fun ownDefault(d: Int = 16) = d\n\
             }) {\n\
                 init {\n\
                     class InEnumInit(val v: Int = 15)\n\
                     InEnumInit().v\n\
                 }\n\
                 fun entryFn(): Int {\n\
                     class InEnumMethod(val v: Int = 11)\n\
                     return t.tag() + InEnumMethod().v\n\
                 }\n\
             },\n\
             SECOND(object : Tag { override fun tag(a: Int) = a + 20 }) {\n\
                 fun directDefault(y: Int = 17): Int = y\n\
             };\n\
         }\n\
         class PrimaryDefaultHolder(val v: Int = eval {\n\
             class InPrimaryDefault(val d: Int = 14)\n\
             InPrimaryDefault().d\n\
         })\n\
         class Holder(seed: Int) {\n\
             private var backing: Int = 0\n\
             fun siblingMethod(): Int = 1\n\
             val prop: Int = eval {\n\
                 class InProp(val v: Int = 2)\n\
                 InProp().v\n\
             }\n\
             val propGetter: Int\n\
                 get() {\n\
                     class InGetter(val v: Int = 12)\n\
                     return InGetter().v\n\
                 }\n\
             var propSetter: Int\n\
                 get() = backing\n\
                 set(value) {\n\
                     class InSetter(val v: Int = 13)\n\
                     backing = value + InSetter().v\n\
                 }\n\
             init {\n\
                 class InInit(val v: Int = 3)\n\
                 InInit().v\n\
             }\n\
             constructor(a: Int, b: Int) : this(a) {\n\
                 class InSecondary(val v: Int = 4)\n\
                 InSecondary().v + b\n\
             }\n\
             fun method(): Int {\n\
                 class Worker {\n\
                     fun before() = 5\n\
                     val field = 6\n\
                     fun defaulted(x: Int = 7) = before() + field + x + after()\n\
                     fun after() = 8\n\
                     fun make() = object {\n\
                         fun read(d: Int = 9) = d\n\
                     }\n\
                 }\n\
                 val host = object {\n\
                     fun runLocal(): Int {\n\
                         class Inner(val y: Int = 10)\n\
                         return Inner().y\n\
                     }\n\
                 }\n\
                 return Worker().defaulted() + Worker().make().read() + host.runLocal() + prop + PrimaryDefaultHolder().v\n\
             }\n\
         }\n",
    )
    .with_file_stem("LocalDefaultMemberContainers")];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        |_, _| {},
        &mut diagnostics,
    );

    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    assert!(analysis.streamed.is_some(), "Pass 1 must finalize");
    let census = crate::compiler::check_frontend_only(analysis, &mut diagnostics);
    assert!(census.failures.is_empty(), "{:?}", census.failures);
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
}

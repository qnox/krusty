use super::common;
#[test]
fn probe() {
    for (name, src) in [
        ("N", "@JvmInline value class Inner(val s: String)\n@JvmInline value class B(val i: Inner)\nfun box(): String = \"OK\"\n"),
        ("I", "@JvmInline value class B(val a: Int?)\nfun box(): String = \"OK\"\n"),
        ("L", "@JvmInline value class B(val a: java.util.ArrayList<String>)\nfun box(): String = \"OK\"\n"),
        ("A", "@JvmInline value class B(val a: Array<String>)\nfun box(): String = \"OK\"\n"),
        ("S", "@JvmInline value class B(val s: String)\nfun box(): String = \"OK\"\n"),
        ("G", "@JvmInline value class Inner<T : String>(val result: T)\n@JvmInline value class B<T : Inner<String>>(val s: T)\nfun box(): String = \"OK\"\n"),
    ] {
        let classes = common::classes_against_kotlinc_module(&[("Probe.kt", src)]);
        for (n, r) in &classes.reference {
            let ours = &classes.krusty[n];
            if r != ours {
                println!("{name}: {n}\n{}", common::exact_class_difference(n, r, ours));
            } else { println!("{name}: {n} identical"); }
        }
    }
}

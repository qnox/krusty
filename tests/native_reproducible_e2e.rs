//! A Native compilation of the same sources is the same bytes every time, whatever the process's
//! hash seeds, so a build can be cached and compared.

use super::common;

fn program(files: usize) -> Vec<(String, String)> {
    (0..files)
        .map(|index| {
            let source = format!(
                "val table{index} = listOf(\"a{index}\", \"b\").map {{ it.length + {index} }}\n\
                 val ordered{index}: Comparator<String> = String.CASE_INSENSITIVE_ORDER\n\
                 fun use{index}(f: (Int) -> String, g: (String, Int) -> Boolean): String =\n\
                 \x20   f(table{index}.sum()) + setOf(\"x\", \"y\").joinToString() +\n\
                 \x20   mapOf({index} to \"v\").entries.joinToString() + g(\"s\", {index})\n"
            );
            (format!("F{index}"), source)
        })
        .collect()
}

#[test]
fn native_objects_are_identical_across_compilations() {
    let owned = program(200);
    let sources: Vec<(&str, &str)> = owned
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let target = krusty_native::NativeTarget::host().expect("a Native host");
    let first = common::native_objects(&sources, target, None);
    let first = match first {
        Ok(first) => first,
        Err(common::native_backend::NativeBox::Unavailable) => return,
        Err(other) => panic!("the program must compile: {other:?}"),
    };
    // Each compilation's hash maps draw their own random keys, so a few compilations are a few
    // independent orders.
    for _ in 0..4 {
        let again = common::native_objects(&sources, target, None).expect("a later compilation");
        assert_eq!(first.len(), again.len());
        for (index, (a, b)) in first.iter().zip(&again).enumerate() {
            assert!(a == b, "object {index} differs between compilations");
        }
    }
}

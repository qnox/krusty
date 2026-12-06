//! Whether a compiled class calls a method, for the binaries that inspect a splice.

/// Whether `bytes` contains a CALL to `callee` — a method reference an instruction names, rather
/// than the name appearing anywhere in the class.
///
/// A spliced inline function's name still occurs in the class: its inline-depth marker
/// (`$i$f$<callee>`) is a debug-table entry, and the source map names the file it came from. Those
/// are not calls, and the reference compiler emits them too, so a byte search for the name answers
/// a different question from the one a splice test is asking. `invokedynamic` is not a call of
/// `callee`: its bootstrap name is not the function the splice removed.
pub fn class_calls_method(bytes: &[u8], callee: &str) -> bool {
    let bodies = krusty::jvm::classreader::ClassBodies::parse(std::sync::Arc::new(bytes.to_vec()))
        .expect("class under call inspection parses");
    let methods = bodies
        .coded_methods()
        .map(|(name, descriptor)| (name.to_string(), descriptor.to_string()))
        .collect::<Vec<_>>();
    for (name, descriptor) in methods {
        let code = bodies
            .method_code(&name, &descriptor)
            .unwrap_or_else(|| panic!("coded method {name}{descriptor} has no readable body"));
        let instructions = krusty::jvm::inline::disassemble(&code.code)
            .unwrap_or_else(|| panic!("coded method {name}{descriptor} does not disassemble"));
        for instruction in &instructions {
            if let Some((_, method, _, _)) =
                krusty::jvm::inline::invoked_method(instruction, &code.source_cp)
            {
                if method == callee {
                    return true;
                }
            }
        }
    }
    false
}

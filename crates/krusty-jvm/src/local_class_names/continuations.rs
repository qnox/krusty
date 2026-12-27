//! The names of suspend functions' continuation classes and the declaration paths kotlinc gives
//! them.

use krusty::ir::{IrExpr, IrFile};
use krusty::types::{type_name, TypeName};

/// How many SUSPEND functions sharing this one's continuation NAME the file declares before it.
///
/// A continuation class is named after the method it re-enters, so two overloads would share one —
/// and they do not share a spill layout, so whichever class loses the name resumes against fields it
/// does not have (`NoSuchFieldError`). Both machines number the later one.
///
/// This answers for a suspend function that has NO source declaration behind it — a lowering-made
/// one, which no frontend pass could have reserved a position for. A declared function reads its
/// position from [`continuation_ordinal`] instead of counting anything here.
fn same_name_ordinal(ir: &IrFile, fid: u32) -> usize {
    let function = &ir.functions[fid as usize];
    let name = continuation_source_name(ir, fid);
    ir.functions
        .iter()
        .enumerate()
        .take(fid as usize)
        .filter(|(other_fid, other)| {
            let other_fid = *other_fid as u32;
            continuation_source_name(ir, other_fid) == name
                && other.dispatch_receiver == function.dispatch_receiver
                && ir.suspend_funs.contains(&other_fid)
                && !ir.foreign_inline_templates.contains(&other_fid)
        })
        .count()
}

/// The source identity used in a generated continuation class name.
///
/// A source-declared function keeps this independently from its physical JVM method name, which
/// may be value-class-mangled or changed by `@JvmName`. A lowering-made function has no source
/// declaration and therefore owns its generated name directly. In particular, never split a JVM
/// name on `-`: that character is valid inside a backticked Kotlin identifier.
///
/// A lifted lambda or local function records its enclosing callable as its source name, which is
/// not its own identity: its continuation keeps the implementation name it was lifted under, so it
/// cannot take the `<owner>$<enclosing>$N` name of the enclosing function's own classes.
///
/// A lambda converted to a functional interface is that interface's method of its class, so its
/// continuation is named for the method it re-enters (`Owner$lambda$1$emit$1`).
pub(crate) fn continuation_source_name(ir: &IrFile, fid: u32) -> &str {
    if let Some(method) = sam_method_implemented_by(ir, fid) {
        return method;
    }
    if let Some((_, site)) = ir.lifted_functions.get(&fid) {
        // A local function's continuation is named after the method it is lifted into
        // (`outer$step`), which lifting has numbered but not yet applied to the function.
        if let Some(lifted) = ir
            .lifted_names
            .get(&fid)
            .filter(|_| site.is_local_function())
        {
            return lifted;
        }
    }
    if ir.lambda_origins.contains_key(&fid) || ir.lifted_functions.contains_key(&fid) {
        return &ir.functions[fid as usize].name;
    }
    match ir.facts(fid).source_name.as_ref() {
        Some(name) => name,
        None => {
            assert!(
                !ir.facts(fid).source_order.is_some(),
                "source suspend function {fid} has no recorded source name"
            );
            &ir.functions[fid as usize].name
        }
    }
}

/// The name of the functional interface method that the realized lambda class `fid` implements.
fn sam_method_implemented_by(ir: &IrFile, fid: u32) -> Option<&str> {
    ir.classes.iter().find_map(|class| {
        let lambda = class
            .lambda
            .as_ref()
            .filter(|lambda| lambda.invoke == fid)?;
        lambda.sam.as_ref().map(|target| target.method.as_str())
    })
}

/// The 1-based `$N` the continuation class of `fid` takes in its `<owner>$<function>` sequence.
///
/// The sequence is shared with the anonymous objects those bodies declare, and the pass that names
/// those objects is the one that leaves a position free for each suspend function, in declaration
/// order. It publishes which position it left — `FunctionFacts::continuation_ordinal` — so there is one
/// numbering, computed once. Nothing here re-derives it from a class name.
pub(crate) fn continuation_ordinal(ir: &IrFile, fid: u32) -> usize {
    match ir.facts(fid).continuation_ordinal.as_ref() {
        Some(&ordinal) => ordinal as usize,
        None => {
            assert!(
                !ir.facts(fid).source_order.is_some(),
                "source suspend function {fid} has no published continuation ordinal"
            );
            // A lowering-made function has no source declaration, so no anonymous source object
            // can consume its generated sequence. Its target-private overloads number themselves.
            // A callable-reference SAM adapter is emitted as its own class at this same
            // `{owner}${function}$1` spelling. Leaving the continuation there replaces the
            // adapter, and the call site still constructs it with the function value.
            let occupied = usize::from(sam_adapter_class_occupies_first_ordinal(ir, fid));
            same_name_ordinal(ir, fid) + 1 + occupied
        }
    }
}

/// Whether `fid` is the forwarding method of a callable-reference SAM adapter.
///
/// The exact `impl_fn` edge and checked `function_adapter` role identify this class. Its generated
/// function spelling is deliberately not semantic input.
fn sam_adapter_class_occupies_first_ordinal(ir: &IrFile, fid: u32) -> bool {
    ir.exprs.iter().any(|expression| {
        matches!(
            expression,
            IrExpr::Lambda {
                impl_fn,
                sam: Some(target),
                ..
            } if *impl_fn == fid && target.function_adapter
        )
    })
}

/// The continuation class for an ordinal from [`continuation_ordinal`]. The one place a generated
/// continuation class is spelled.
pub(crate) fn continuation_class_name(owner: &str, function: &str, ordinal: usize) -> String {
    format!("{owner}${function}${ordinal}")
}

/// The enclosing function name `kotlinc`'s `ClassCodegen` uses in `declaration_paths` for
/// `InnerClasses` ordering: value-class mangling and `$suspendImpl` apply, whereas `@JvmName` and
/// internal module mangling do not.
fn continuation_declaration_name(ir: &IrFile, fid: u32, source_name: &str) -> String {
    let base = if ir.lambda_origins.contains_key(&fid) || ir.lifted_functions.contains_key(&fid) {
        source_name
    } else {
        super::ir_declaration_function_name(ir, fid)
    };
    if crate::suspend_impls::moves_to_suspend_impl(ir, fid) {
        crate::suspend_impls::suspend_impl_name(base)
    } else {
        base.to_owned()
    }
}

/// Name the continuation class of suspend function `fid` under `owner`, its dispatch receiver
/// `host`'s internal name or the file facade's, and record kotlinc's `fqNameWhenAvailable` of it:
/// kotlinc declares a continuation class in the function it drives (`Task.run.<no name provided>`).
///
/// The classfile name uses the recorded SOURCE function name, never the value-class-mangled JVM
/// name. A backticked source identifier may itself contain `-`, so physical spelling cannot
/// recover it. Its `declaration_paths` entry uses kotlinc's lowered IR function name so
/// `InnerClasses` ordering matches kotlinc across value-class-mangled and `$suspendImpl` methods.
pub(crate) fn name_continuation(
    ir: &mut IrFile,
    fid: u32,
    owner: &str,
    host: Option<TypeName>,
    facade: &str,
) -> String {
    let function = continuation_source_name(ir, fid);
    let name = continuation_class_name(owner, function, continuation_ordinal(ir, fid));
    let declaration = continuation_declaration_name(ir, fid, function);
    let path = format!(
        "{}.{declaration}.<no name provided>",
        super::host_path(ir, host, facade)
    );
    ir.declaration_paths.insert(type_name(&name), path);
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::IrFunction;
    use krusty::types::Ty;

    #[test]
    fn foreign_inline_templates_do_not_advance_same_name_continuation_ordinal() {
        let mut ir = IrFile::default();
        for fid in 0..2u32 {
            ir.functions.push(IrFunction {
                name: "prepareGet".into(),
                params: Vec::new(),
                ret: Ty::Unit,
                body: None,
                is_static: true,
                dispatch_receiver: None,
                param_checks: Vec::new(),
            });
            ir.facts_mut(fid).source_name = Some("prepareGet".into());
            ir.suspend_funs.push(fid);
        }
        ir.foreign_inline_templates.insert(0);
        ir.inline_only_fns.insert(0);

        assert_eq!(same_name_ordinal(&ir, 1), 0);
        assert_eq!(continuation_ordinal(&ir, 1), 1);
    }

    #[test]
    fn continuation_declaration_paths_follow_mangled_and_suspend_impl_names() {
        let mut ir = IrFile::default();
        let owner_name = type_name("sample/Base");
        let mut base = krusty::ir::IrClass::synthetic(owner_name);
        base.is_open = true;
        ir.add_class(base);

        let mangled = ir.add_fun(IrFunction {
            name: "ext--4ihOnM".into(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.facts_mut(mangled).source_name = Some("ext".into());
        ir.facts_mut(mangled).continuation_ordinal = Some(1);
        ir.suspend_funs.push(mangled);

        let unit = ir.add_expr(IrExpr::UnitInstance);
        let open_mangled = ir.add_fun(IrFunction {
            name: "f-iN4I1gs".into(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: Some(unit),
            is_static: false,
            dispatch_receiver: Some(owner_name),
            param_checks: Vec::new(),
        });
        ir.facts_mut(open_mangled).source_name = Some("f".into());
        ir.facts_mut(open_mangled).continuation_ordinal = Some(2);
        ir.suspend_funs.push(open_mangled);
        ir.open_methods.insert(open_mangled);

        let jvm_named = ir.add_fun(IrFunction {
            name: "aaaSusp".into(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.facts_mut(jvm_named).source_name = Some("zzzSusp".into());
        ir.facts_mut(jvm_named).continuation_ordinal = Some(1);
        ir.suspend_funs.push(jvm_named);
        ir.function_annotations.insert(
            jvm_named,
            krusty::ir::DeclarationAnnotations::new(vec![krusty::ir::RetainedAnnotation {
                retention: krusty::ir::AnnoRetention::Binary,
                annotation: krusty::ir::AppliedAnnotation {
                    source_line: 0,
                    internal: krusty::types::wk::jvm_name(),
                    values: vec![(
                        "name".to_string(),
                        krusty::ir::AnnoValue::Const(krusty::ir::IrConst::String("aaaSusp".into())),
                    )],
                    written_order: None,
                },
                facts: Default::default(),
            }]),
        );

        let mangled_class =
            name_continuation(&mut ir, mangled, "sample/TestKt", None, "sample/TestKt");
        let open_class = name_continuation(
            &mut ir,
            open_mangled,
            "sample/Base",
            Some(owner_name),
            "sample/TestKt",
        );
        let jvm_named_class =
            name_continuation(&mut ir, jvm_named, "sample/TestKt", None, "sample/TestKt");

        assert_eq!(mangled_class, "sample/TestKt$ext$1");
        assert_eq!(
            ir.declaration_paths
                .get(&type_name(&mangled_class))
                .map(String::as_str),
            Some("sample.TestKt.ext--4ihOnM.<no name provided>")
        );
        assert_eq!(open_class, "sample/Base$f$2");
        assert_eq!(
            ir.declaration_paths
                .get(&type_name(&open_class))
                .map(String::as_str),
            Some("sample.Base.f-iN4I1gs$suspendImpl.<no name provided>")
        );
        assert_eq!(jvm_named_class, "sample/TestKt$zzzSusp$1");
        assert_eq!(
            ir.declaration_paths
                .get(&type_name(&jvm_named_class))
                .map(String::as_str),
            Some("sample.TestKt.zzzSusp.<no name provided>")
        );
    }
}

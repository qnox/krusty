/// The function a body is lowered for, spelled for a diagnostic: its declaring class and name as
/// `` `Owner.name` ``, followed by where that class is declared when it is a local, anonymous or
/// generated class (`Owner.name` declared in `Outer.run`), or a description of the body when no
/// function encloses it.
pub(super) fn enclosing_function_name(
    ir: &krusty::ir::IrFile,
    scope: &krusty::ir::IrEnclosure,
) -> String {
    use krusty::ir::IrEnclosure;
    let function = match scope {
        IrEnclosure::Function(function)
        | IrEnclosure::DefaultFunction(function)
        | IrEnclosure::Lambda(function)
        | IrEnclosure::VersionWrapper { function, .. } => *function,
        _ => return "a body outside any function".to_owned(),
    };
    let function = &ir.functions[function as usize];
    let Some(owner) = function.dispatch_receiver else {
        return format!("`{}`", function.name);
    };
    let spelled = format!("`{}.{}`", owner.render(), function.name);
    match ir
        .classes
        .iter()
        .find(|class| class.fq_name == owner)
        .and_then(|class| class.enclosure.as_ref())
    {
        Some(enclosure @ (IrEnclosure::Function(_) | IrEnclosure::Lambda(_))) => {
            format!(
                "{spelled} declared in {}",
                enclosing_function_name(ir, enclosure)
            )
        }
        _ => spelled,
    }
}

#[cfg(test)]
mod tests {
    use super::enclosing_function_name;
    use krusty::ir::{IrClass, IrEnclosure, IrFile, IrFunction};
    use krusty::types::{type_name, Ty};

    fn function(ir: &mut IrFile, name: &str, owner: Option<&str>) -> u32 {
        ir.add_fun(IrFunction {
            name: name.to_string(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: owner.is_none(),
            dispatch_receiver: owner.map(type_name),
            param_checks: Vec::new(),
        })
    }

    #[test]
    fn a_member_is_named_with_its_class_and_a_top_level_function_alone() {
        let mut ir = IrFile::default();
        let member = function(&mut ir, "invokeSuspend", Some("pkg/Continuation$1"));
        let top_level = function(&mut ir, "run", None);
        assert_eq!(
            enclosing_function_name(&ir, &IrEnclosure::Function(member)),
            "`pkg/Continuation$1.invokeSuspend`"
        );
        assert_eq!(
            enclosing_function_name(&ir, &IrEnclosure::Function(top_level)),
            "`run`"
        );
        assert_eq!(
            enclosing_function_name(&ir, &IrEnclosure::File),
            "a body outside any function"
        );
    }

    #[test]
    fn a_local_class_member_names_the_function_that_declares_the_class() {
        let mut ir = IrFile::default();
        let outer = function(&mut ir, "exchange", Some("pkg/Connection"));
        let inner = function(&mut ir, "invokeSuspend", Some("pkg/Continuation$1"));
        let mut continuation = IrClass::synthetic(type_name("pkg/Continuation$1"));
        continuation.enclosure = Some(IrEnclosure::Function(outer));
        ir.add_class(continuation);
        assert_eq!(
            enclosing_function_name(&ir, &IrEnclosure::Function(inner)),
            "`pkg/Continuation$1.invokeSuspend` declared in `pkg/Connection.exchange`"
        );
    }
}

//! The plain function a program with a `suspend fun main` starts in, for a target whose entry code
//! calls a function: it calls `main` with the continuation the target's stdlib declares for that,
//! as kotlinc's `generateMainFunctionCalls` does.

use crate::ir::{
    Callee, IrCheckedOperation, IrExpr, IrFile, IrFunction, IrPropertyDispatch, MainEntryParameters,
};
use crate::types::Ty;

/// Make a parameterless `suspend fun main` of `ir` the program's entry through a launcher. Runs
/// after `main` has its continuation parameter.
pub(crate) fn launch_suspend_entry(ir: &mut IrFile) -> Result<(), String> {
    let Some(mut entry) = ir.entry_point else {
        return Ok(());
    };
    if entry.parameters != MainEntryParameters::None || !ir.suspend_funs.contains(&entry.function) {
        return Ok(());
    }
    let (property, declared) = ir
        .coroutine_runtime
        .and_then(|runtime| runtime.launch_continuation)
        .ok_or("the target's stdlib declares no continuation to start a `suspend fun main`")?;
    let continuation = ir.add_expr(IrExpr::Checked(Box::new(
        IrCheckedOperation::ExternalPropertyRead {
            target: property,
            dispatch: IrPropertyDispatch::Ordinary,
            receiver: None,
            arguments: Vec::new(),
            parameters: Vec::new(),
            result: declared,
            substitutions: Vec::new(),
            source_receiver: None,
        },
    )));
    ir.set_logical_type(continuation, declared);
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Local {
            function: entry.function,
            type_arguments: Box::default(),
        }),
        dispatch_receiver: None,
        args: vec![continuation],
    });
    ir.set_logical_type(call, ir.functions[entry.function as usize].ret);
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![call],
        value: None,
    });
    let launcher = ir.add_fun(IrFunction {
        name: format!("{}$launch", ir.functions[entry.function as usize].name),
        params: Vec::new(),
        ret: Ty::Unit,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    ir.synthetic_methods.insert(launcher);
    entry.function = launcher;
    ir.entry_point = Some(entry);
    Ok(())
}

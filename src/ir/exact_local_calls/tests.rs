use crate::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib;
use crate::ir::{Callee, IrExpr, IrFile};

const SOURCE: &str = "class It(private val n: Int) : Iterator<Int> {\n\
     private var i = 0\n\
     override fun hasNext(): Boolean = i < n\n\
     override fun next(): Int = i++\n\
     }\n\
     class Rng(private val n: Int) : Iterable<Int> {\n\
     override fun iterator(): Iterator<Int> = It(n)\n\
     }\n\
     fun sum(r: Rng): Long { var s = 0L; for (x in r) s += x; return s }\n\
     fun viaInterface(r: Iterable<Int>): Long { var s = 0L; for (x in r) s += x; return s }\n";

fn expanded() -> IrFile {
    let mut ir = lower_single_source_with_jvm_stdlib(SOURCE, "ExactLocalCalls");
    crate::backend::local_properties::realize_with(
        &mut ir,
        crate::backend::local_properties::MemberAccess::Resolved,
    )
    .expect("realized property accesses");
    let none = vec![false; ir.classes.len()];
    ir.expand_known_calls(&none);
    ir
}

fn external_member_calls(ir: &IrFile, function: &str) -> usize {
    let index = ir
        .functions
        .iter()
        .position(|f| f.name == function)
        .unwrap();
    let mut count = 0;
    let mut pending = vec![ir.functions[index].body.unwrap()];
    while let Some(node) = pending.pop() {
        if matches!(ir.expr(node), IrExpr::Call { callee, dispatch_receiver: Some(_), .. }
            if matches!(**callee, Callee::External { .. }))
        {
            count += 1;
        }
        crate::ir::for_each_child(&ir.exprs, node, &mut |child| pending.push(child));
    }
    count
}

#[test]
fn the_loop_over_an_iterator_made_in_the_function_calls_its_class_directly() {
    let mut ir = expanded();
    assert_eq!(external_member_calls(&ir, "sum"), 2);
    assert_eq!(ir.call_members_of_allocated_locals(), 2);
    assert_eq!(external_member_calls(&ir, "sum"), 0);
}

#[test]
fn a_loop_over_an_unknown_iterable_keeps_its_calls() {
    let mut ir = expanded();
    let before = external_member_calls(&ir, "viaInterface");
    assert_eq!(before, 3);
    ir.call_members_of_allocated_locals();
    assert_eq!(external_member_calls(&ir, "viaInterface"), before);
}

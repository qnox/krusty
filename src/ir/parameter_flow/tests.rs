use super::*;
use crate::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib;

fn flows(source: &str) -> HashMap<String, Vec<(Escape, bool, bool)>> {
    flows_in_program(source, true)
}

fn flows_in_program(
    source: &str,
    closed_world: bool,
) -> HashMap<String, Vec<(Escape, bool, bool)>> {
    let mut ir = lower_single_source_with_jvm_stdlib(source, "ParameterFlows");
    crate::backend::local_properties::realize_with(
        &mut ir,
        crate::backend::local_properties::MemberAccess::Resolved,
    )
    .expect("realized property accesses");
    ir.compute_function_flows(closed_world);
    ir.functions
        .iter()
        .enumerate()
        .filter_map(|(index, function)| {
            let flow = ir.function_flow(index as FunId)?;
            Some((
                function.name.clone(),
                flow.params
                    .iter()
                    .map(|p| (p.escape, p.written, p.read))
                    .collect(),
            ))
        })
        .collect()
}

#[test]
fn reads_writes_returns_and_stores_are_told_apart() {
    let flows = flows(
        "class Box(var n: Int)\n\
         var held: Box? = null\n\
         fun read(b: Box): Int = b.n\n\
         fun write(b: Box) { b.n = 1 }\n\
         fun give(b: Box): Box { return b }\n\
         fun keep(b: Box) { held = b }\n\
         fun passRead(b: Box): Int { return read(b) }\n\
         fun passGive(b: Box): Box { return give(b) }\n\
         fun passKeep(b: Box) { keep(b) }\n\
         fun grow(b: Box) { b.n += 1 }\n\
         fun copyThenKeep(b: Box) { val copy = b; held = copy }\n\
         fun copyThenRead(b: Box): Int { val copy = b; return copy.n }\n",
    );
    assert_eq!(flows["read"], [(Escape::Never, false, true)]);
    assert_eq!(flows["write"], [(Escape::Never, true, false)]);
    assert_eq!(flows["give"], [(Escape::IntoResult, false, false)]);
    assert_eq!(flows["keep"][0].0, Escape::Yes);
    assert_eq!(flows["passRead"], [(Escape::Never, false, true)]);
    assert_eq!(flows["passGive"], [(Escape::IntoResult, false, false)]);
    assert_eq!(flows["passKeep"][0].0, Escape::Yes);
    assert_eq!(flows["grow"], [(Escape::Never, true, true)]);
    assert_eq!(flows["copyThenKeep"][0].0, Escape::Yes);
    assert_eq!(flows["copyThenRead"], [(Escape::Never, false, true)]);
}

const SINKS: &str = "class Item(var n: Int)\n\
     var held: Item? = null\n\
     abstract class Sink { abstract fun take(i: Item)\n abstract fun hold(i: Item) }\n\
     class Counting : Sink() {\n var total = 0\n\
         override fun take(i: Item) { total += i.n }\n\
         override fun hold(i: Item) { held = i } }\n\
     class Skipping : Sink() {\n override fun take(i: Item) { }\n override fun hold(i: Item) { } }\n\
     fun viaTake(s: Sink, i: Item) { s.take(i) }\n\
     fun viaHold(s: Sink, i: Item) { s.hold(i) }\n\
     fun viaBoth(s: Sink, i: Item) { s.take(i); s.hold(i) }\n";

#[test]
fn a_virtual_call_is_what_every_override_the_program_holds_does() {
    let flows = flows(SINKS);
    // Counting.take reads it and Skipping.take ignores it: no override keeps it.
    assert_eq!(flows["viaTake"][1], (Escape::Never, false, true));
    // Counting.hold stores it, so the call may.
    assert_eq!(flows["viaHold"][1].0, Escape::Yes);
    assert_eq!(flows["viaBoth"][1].0, Escape::Yes);
    // The receiver is only dispatched on.
    assert_eq!(flows["viaTake"][0].0, Escape::Never);
}

#[test]
fn a_virtual_call_is_unknown_when_other_files_may_override() {
    let flows = flows_in_program(SINKS, false);
    assert_eq!(flows["viaTake"][1].0, Escape::Yes);
}

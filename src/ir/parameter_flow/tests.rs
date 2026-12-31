use super::*;
use crate::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib;

fn flows(source: &str) -> HashMap<String, Vec<(Escape, bool, bool)>> {
    let mut ir = lower_single_source_with_jvm_stdlib(source, "ParameterFlows");
    crate::backend::local_properties::realize_with(
        &mut ir,
        crate::backend::local_properties::MemberAccess::Resolved,
    )
    .expect("realized property accesses");
    ir.compute_function_flows();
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

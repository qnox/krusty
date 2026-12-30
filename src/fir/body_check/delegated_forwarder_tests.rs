use super::test_support::{checked_function_body_with_platform, jvm_stdlib_semantics};
use crate::fir::{FirBody, FirCallTarget, FirExprId, FirExprKind, ResolvedDelegatedMemberId};

fn collect_calls_and_accesses(
    body: &FirBody,
    out: &mut Vec<(Option<ResolvedDelegatedMemberId>, &'static str)>,
) {
    for raw in 0..body.expression_count() {
        let Some(expr) = body.expr(FirExprId::from_raw(raw as u32)) else {
            continue;
        };
        match &expr.kind {
            FirExprKind::Call(call)
                if !matches!(
                    call.target,
                    FirCallTarget::Classifier { .. }
                        | FirCallTarget::External {
                            inline: crate::libraries::InlineKind::CanInline
                                | crate::libraries::InlineKind::MustInline,
                            ..
                        }
                ) =>
            {
                out.push((call.delegated_forwarder, "call"));
            }
            FirExprKind::Call(_) => {}
            FirExprKind::PropertyRead {
                delegated_forwarder,
                ..
            } => out.push((*delegated_forwarder, "read")),
            FirExprKind::PropertyWrite {
                delegated_forwarder,
                ..
            } => out.push((*delegated_forwarder, "write")),
            FirExprKind::Lambda { body, .. } => collect_calls_and_accesses(body, out),
            _ => {}
        }
    }
}

fn calls_and_accesses(body: &FirBody) -> Vec<(Option<ResolvedDelegatedMemberId>, &'static str)> {
    let mut out = Vec::new();
    collect_calls_and_accesses(body, &mut out);
    out
}

#[test]
fn delegated_forwarder_selected_for_direct_and_inherited_receivers_but_stopped_by_override() {
    let source = r#"
interface Ops<T> {
    fun accept(x: T): String
    var T.extSlot: String
}

class Impl(private val box: Array<String>) : Ops<String> {
    override fun accept(x: String): String = x + box[0]
    override var String.extSlot: String
        get() = this + ":" + box[0]
        set(value) { box[0] = this + "=" + value }
}

open class Base(private val d: Ops<String>) : Ops<String> by d
open class Sub(d: Ops<String>) : Base(d)
class OverrideSub(d: Ops<String>) : Base(d) {
    override fun accept(x: String): String = "override:" + x
    override var String.extSlot: String
        get() = "override:" + this
        set(value) {}
}

fun callDirect(b: Base): String {
    return with(b) {
        "a".extSlot = b.accept("x")
        "b".extSlot
    }
}

fun callSub(s: Sub): String {
    return with(s) {
        "a".extSlot = s.accept("x")
        "b".extSlot
    }
}

fun callOverrideSub(o: OverrideSub): String {
    return with(o) {
        "a".extSlot = o.accept("x")
        "b".extSlot
    }
}

fun callInterface(ops: Ops<String>): String {
    return with(ops) {
        "a".extSlot = ops.accept("x")
        "b".extSlot
    }
}
"#;

    let (direct_body, index) =
        checked_function_body_with_platform(source, "callDirect", jvm_stdlib_semantics());
    let base_decl = index
        .classifier_declaration(crate::types::type_name("Base"))
        .expect("Base classifier");
    let direct_hits = calls_and_accesses(&direct_body);
    let selected: Vec<_> = direct_hits
        .iter()
        .filter_map(|(forwarder, kind)| Some(((*forwarder)?, *kind)))
        .collect();
    assert_eq!(
        selected.len(),
        3,
        "expected call, write, read forwarders: {direct_hits:?}"
    );
    assert!(selected.iter().all(|(id, _)| id.classifier == base_decl));

    let (sub_body, _) =
        checked_function_body_with_platform(source, "callSub", jvm_stdlib_semantics());
    let sub_selected: Vec<_> = calls_and_accesses(&sub_body)
        .iter()
        .filter_map(|(forwarder, kind)| Some(((*forwarder)?, *kind)))
        .collect();
    assert_eq!(
        sub_selected.len(),
        3,
        "subclass inheriting Base must select Base forwarders"
    );
    assert!(sub_selected
        .iter()
        .all(|(id, _)| id.classifier == base_decl));

    let (override_body, _) =
        checked_function_body_with_platform(source, "callOverrideSub", jvm_stdlib_semantics());
    assert!(
        calls_and_accesses(&override_body)
            .iter()
            .all(|(forwarder, _)| forwarder.is_none()),
        "subclass override must stop delegated forwarder selection"
    );

    let (iface_body, _) =
        checked_function_body_with_platform(source, "callInterface", jvm_stdlib_semantics());
    assert!(
        calls_and_accesses(&iface_body)
            .iter()
            .all(|(forwarder, _)| forwarder.is_none()),
        "interface receiver must not select concrete forwarder"
    );
}

#[test]
fn a_collection_member_records_the_forwarder_whatever_the_platform_names_it() {
    let source = r#"
class DelegatedList(private val inner: MutableList<String>) : MutableList<String> by inner

fun exercise(list: DelegatedList): Boolean {
    val removed = list.removeAt(0)
    return list.contains(removed) && list.size > 0
}
"#;
    let (body, index) =
        checked_function_body_with_platform(source, "exercise", jvm_stdlib_semantics());
    let selected: Vec<_> = calls_and_accesses(&body)
        .into_iter()
        .map(|(forwarder, kind)| {
            let member = forwarder.and_then(|id| index.delegated_function(id));
            (member.map(|function| function.name.as_ref()), kind)
        })
        .collect();
    assert_eq!(
        selected,
        vec![
            (Some("removeAt"), "call"),
            (Some("contains"), "call"),
            (None, "read"),
        ]
    );
}

#[test]
fn a_super_access_records_the_forwarder_of_the_class_that_delegates() {
    let source = r#"
interface Ops<T> {
    fun accept(x: T): T
    fun count(): Int
    var slot: T
}

open class Base(d: Ops<Int>) : Ops<Int> by d
open class Middle(d: Ops<Int>) : Base(d) {
    override fun count(): Int = 1
}
class Sub(d: Ops<Int>) : Middle(d) {
    fun delegated(): Int {
        super.slot = super.accept(1)
        return super.slot
    }

    fun overridden(): Int = super.count()
}
"#;
    let (body, index) =
        checked_function_body_with_platform(source, "delegated", jvm_stdlib_semantics());
    let base = index
        .classifier_declaration(crate::types::type_name("Base"))
        .expect("Base classifier");
    let selected: Vec<_> = calls_and_accesses(&body)
        .iter()
        .map(|(forwarder, _)| forwarder.map(|id| id.classifier))
        .collect();
    assert_eq!(selected, vec![Some(base); 3]);

    let (body, _) =
        checked_function_body_with_platform(source, "overridden", jvm_stdlib_semantics());
    assert_eq!(calls_and_accesses(&body), vec![(None, "call")]);
}

#[test]
fn a_class_records_the_inherited_forwarders_an_added_interface_is_implemented_by() {
    let source = r#"
interface Ops<T> {
    val slot: T
    fun accept(x: T): T
    fun count(): Int
}

interface Added {
    val slot: Int
    fun accept(x: Int): Int
    fun count(): Int
}

open class Base(d: Ops<Int>) : Ops<Int> by d
open class Middle(d: Ops<Int>) : Base(d) {
    override fun count(): Int = 1
}
class Sub(d: Ops<Int>) : Middle(d), Added
class Same(d: Ops<Int>) : Middle(d), Ops<Int>

fun probe(sub: Sub): Int = sub.accept(1)
"#;
    let (_, index) = checked_function_body_with_platform(source, "probe", jvm_stdlib_semantics());
    let declaration = |name: &str| {
        index
            .classifier_declaration(crate::types::type_name(name))
            .expect("published classifier")
    };
    let sub = index.inherited_forwarders(declaration("Sub"));
    let edges: Vec<_> = sub
        .iter()
        .map(|inherited| {
            (
                inherited.forwarder.classifier,
                inherited.owner,
                inherited.function_targets().count(),
                inherited.property_targets().count(),
            )
        })
        .collect();
    let base = (declaration("Base"), crate::types::type_name("Base"));
    assert_eq!(edges, vec![(base.0, base.1, 0, 1), (base.0, base.1, 1, 0)]);
    // An interface the superclass already implements adds nothing.
    assert!(index.inherited_forwarders(declaration("Same")).is_empty());
}

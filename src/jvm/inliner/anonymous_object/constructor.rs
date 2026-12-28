//! The regenerated class's constructor: kotlinc's `extractParametersMappingAndPatchConstructor` and
//! `generateConstructorAndFields` for an object none of whose constructor arguments is an inline
//! lambda.
//!
//! The original constructor stores each captured value (`$x`, `this$0`, `receiver$0`) into its
//! field straight from its parameter. Those stores are taken out of the copied body; the new
//! constructor declares the captured fields afresh and stores every one of them first, then runs
//! what is left of the original body.

use crate::fx_hash::HashMap;

use crate::jvm::method_node::{Insn, MethodNode, Node};

use super::{is_captured_field_name, RegenerationError};

const ALOAD: u8 = 0x19;
const PUTFIELD: u8 = 0xb5;
const GETFIELD: u8 = 0xb4;

/// A captured field the new constructor declares and stores from its parameter at `slot`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CapturedField {
    pub name: String,
    pub desc: String,
    pub slot: u16,
}

/// The constructor of the regenerated class.
pub(super) struct Constructor {
    /// The new constructor's descriptor (`newConstructorDescriptor`).
    pub desc: String,
    /// The captured fields it stores, in parameter order.
    pub fields: Vec<CapturedField>,
    /// The original body without its captured-field stores, still to be copied.
    pub body: MethodNode,
}

/// A captured field the original class declares.
pub(super) struct DeclaredCapture<'a> {
    pub name: &'a str,
    pub desc: &'a str,
}

/// Take the captured-field stores out of `original`, the constructor of `owner`
/// (`findCapturedFieldAssignmentInstructions`), and plan the new constructor for a call through
/// `call_desc`. Every field of `declared` must be stored exactly once, as
/// `aload 0; <load of its parameter>; putfield owner.field`, from a parameter of its own type;
/// any other store or read of a captured field is refused, since the copy declares only these.
pub(super) fn extract(
    original: &MethodNode,
    owner: &str,
    declared: &[DeclaredCapture<'_>],
    call_desc: &str,
) -> Result<Constructor, RegenerationError> {
    let unsupported = RegenerationError::Unsupported;
    let arguments =
        argument_descriptors(call_desc).ok_or(unsupported("a malformed constructor descriptor"))?;
    // The parameter that starts at each slot.
    let mut parameters: HashMap<u16, &str> = HashMap::default();
    let mut slot = 1u16;
    for argument in &arguments {
        parameters.insert(slot, argument);
        slot += descriptor_words(argument);
    }

    let mut body = original.clone();
    let mut captured: Vec<CapturedField> = Vec::new();
    let mut remove = Vec::new();
    for (at, entry) in body.nodes.iter().enumerate() {
        let Node::Insn(Insn::Field {
            op: PUTFIELD,
            owner: field_owner,
            name,
            desc,
        }) = entry
        else {
            continue;
        };
        if field_owner != owner
            || !declared
                .iter()
                .any(|field| field.name == name && field.desc == desc)
            || at < 2
        {
            continue;
        }
        let (
            Node::Insn(Insn::Var { op: ALOAD, slot: 0 }),
            Node::Insn(Insn::Var { op: load, slot }),
        ) = (&body.nodes[at - 2], &body.nodes[at - 1])
        else {
            continue;
        };
        let from_parameter = parameters
            .get(slot)
            .is_some_and(|parameter| parameter == desc);
        if *load != load_opcode(desc) || !from_parameter {
            continue;
        }
        if captured.iter().any(|field| field.name == *name) {
            return Err(unsupported("a captured field stored twice"));
        }
        captured.push(CapturedField {
            name: name.to_string(),
            desc: desc.to_string(),
            slot: *slot,
        });
        remove.extend([at - 2, at - 1, at]);
    }
    if captured.len() != declared.len() {
        return Err(unsupported(
            "a captured field its constructor does not store",
        ));
    }
    for at in remove.into_iter().rev() {
        body.nodes.remove(at);
    }
    // What is left may read a captured field from `this`, after the stores: the copy declares the
    // same field and stores it first. Any other access is refused.
    if !reads_captured_fields_from_this(&body, owner, declared) {
        return Err(unsupported(
            "a constructor that accesses a captured field other than by storing its parameter",
        ));
    }

    captured.sort_by_key(|field| field.slot);
    let desc = format!("({})V", arguments.concat());
    Ok(Constructor {
        desc,
        fields: captured,
        body,
    })
}

/// Whether every access to a captured field in `code` reads one `old` declares, from `this`: the
/// copy declares the same field, so the read stays as kotlinc's field remapper leaves it.
pub(super) fn reads_captured_fields_from_this(
    code: &MethodNode,
    old: &str,
    declared: &[DeclaredCapture<'_>],
) -> bool {
    let mut previous: Option<&Insn> = None;
    for entry in &code.nodes {
        let Node::Insn(insn) = entry else {
            previous = None;
            continue;
        };
        if let Insn::Field {
            op,
            owner,
            name,
            desc,
        } = insn
        {
            if (*op == GETFIELD || *op == PUTFIELD) && is_captured_field_name(name) {
                let direct = *op == GETFIELD
                    && owner == old
                    && declared
                        .iter()
                        .any(|field| field.name == name && field.desc == desc)
                    && matches!(previous, Some(Insn::Var { op: ALOAD, slot: 0 }));
                if !direct {
                    return false;
                }
            }
        }
        previous = Some(insn);
    }
    true
}

/// Rename every access in `code` to the field `from` of `owner` to `to`.
pub(super) fn rename_field(code: &mut MethodNode, owner: &str, from: &str, to: &str) {
    for entry in &mut code.nodes {
        if let Node::Insn(Insn::Field {
            owner: field_owner,
            name,
            ..
        }) = entry
        {
            if field_owner == owner && name == from {
                *name = to.to_string().into();
            }
        }
    }
}

impl Constructor {
    /// The captured fields the original constructor stores the arguments at `arguments` of
    /// `call_desc` in; an argument it keeps in no field has none.
    pub(super) fn argument_fields(
        &self,
        call_desc: &str,
        arguments: &[usize],
    ) -> Result<Vec<String>, RegenerationError> {
        let descriptors = argument_descriptors(call_desc).ok_or(RegenerationError::Unsupported(
            "a malformed constructor descriptor",
        ))?;
        let mut fields = Vec::new();
        let mut slot = 1u16;
        for (index, argument) in descriptors.iter().enumerate() {
            if arguments.contains(&index) {
                fields.extend(
                    self.fields
                        .iter()
                        .filter(|field| field.slot == slot)
                        .map(|field| field.name.clone()),
                );
            }
            slot += descriptor_words(argument);
        }
        Ok(fields)
    }

    /// The captured field the constructor, called through `call_desc`, stores its argument at
    /// `index` in: the field a copy that inlines a lambda passed there reads it from.
    pub(super) fn field_of_argument(&self, call_desc: &str, index: usize) -> Option<&str> {
        let slot = 1 + argument_descriptors(call_desc)?
            .get(..index)?
            .iter()
            .map(|argument| descriptor_words(argument))
            .sum::<u16>();
        self.fields
            .iter()
            .find(|field| field.slot == slot)
            .map(|field| field.name.as_str())
    }

    /// The order the copy takes the lambdas passed as the arguments at `lambda_arguments` of
    /// `call_desc` in, as positions in `lambda_arguments`: first each lambda the original keeps in
    /// a field, in the order it stores the fields (`findCapturedFieldAssignmentInstructions`), then
    /// each it only reads from its parameter, in argument order. The lambdas' captured values
    /// follow the other arguments in this order.
    pub(super) fn lambda_order(
        &self,
        call_desc: &str,
        lambda_arguments: &[usize],
    ) -> Result<Vec<usize>, RegenerationError> {
        let arguments = argument_descriptors(call_desc).ok_or(RegenerationError::Unsupported(
            "a malformed constructor descriptor",
        ))?;
        let mut slot = 1u16;
        let mut slots = Vec::with_capacity(arguments.len());
        for argument in &arguments {
            slots.push(slot);
            slot += descriptor_words(argument);
        }
        let slot_of = |position: usize| slots.get(lambda_arguments[position]).copied();
        let mut order: Vec<usize> = self
            .fields
            .iter()
            .filter_map(|field| {
                (0..lambda_arguments.len()).find(|&position| slot_of(position) == Some(field.slot))
            })
            .collect();
        for position in 0..lambda_arguments.len() {
            if !order.contains(&position) {
                order.push(position);
            }
        }
        Ok(order)
    }

    /// kotlinc's constructor for a copy that inlines the lambdas passed as the arguments at
    /// `lambda_arguments` of `call_desc`: each lambda's field and parameter go, and the values the
    /// lambdas capture, `recaptured` as `(field, descriptor)`, are taken after the other arguments
    /// and kept in fields of their own. The other arguments close up over the lambdas' slots.
    ///
    /// The original constructor reads a lambda it invokes while the object is initialized from its
    /// parameter, whether or not it also keeps it in a field (one it invokes only there it keeps in
    /// none). Each such read becomes a read of `owner`'s field for the lambda, under a name no field
    /// of the original has when there is no field, so the constructor's body inlines it as a method
    /// of the copy inlines a lambda its field holds (kotlinc's `MethodInliner` over the
    /// constructor, with the lambdas as its functional arguments).
    ///
    /// The lambdas' fields, in `lambda_arguments` order, and whether what is left of the original
    /// body reads one of them, so that the constructor's body inlines it.
    pub(super) fn inline_lambdas(
        &mut self,
        owner: &str,
        call_desc: &str,
        lambda_arguments: &[usize],
        recaptured: &[(String, String)],
    ) -> Result<(Vec<String>, bool), RegenerationError> {
        let unsupported = RegenerationError::Unsupported;
        let arguments = argument_descriptors(call_desc)
            .ok_or(unsupported("a malformed constructor descriptor"))?;
        // Each argument's slot in the original constructor and, unless it is a lambda, in the new.
        let mut slots: Vec<(u16, Option<u16>)> = Vec::with_capacity(arguments.len());
        let (mut old, mut new) = (1u16, 1u16);
        for (index, argument) in arguments.iter().enumerate() {
            let words = descriptor_words(argument);
            if lambda_arguments.contains(&index) {
                slots.push((old, None));
            } else {
                slots.push((old, Some(new)));
                new += words;
            }
            old += words;
        }
        let (old_end, kept_end) = (old, new);
        let recaptured_words: u16 = recaptured
            .iter()
            .map(|(_, desc)| descriptor_words(desc))
            .sum();
        let new_end = kept_end + recaptured_words;
        // The analyzed frame must follow the same shift as each non-parameter local, including
        // the words reserved for parameters the constructor never reads.
        let max_locals = self
            .body
            .max_locals
            .checked_sub(old_end)
            .and_then(|locals| new_end.checked_add(locals))
            .ok_or(unsupported("an invalid constructor local frame"))?;
        // `None` for a lambda's slot, which nothing may read any more.
        let place = |slot: u16| -> Option<u16> {
            if slot == 0 {
                return Some(0);
            }
            if slot >= old_end {
                return Some(slot - old_end + new_end);
            }
            slots
                .iter()
                .find(|(old, _)| *old == slot)
                .and_then(|&(_, new)| new)
        };
        let mut fields = Vec::new();
        for &argument in lambda_arguments {
            let slot = slots[argument].0;
            let field = match self.fields.iter().position(|field| field.slot == slot) {
                Some(at) => self.fields.remove(at).name,
                None => self.unused_field_name(argument),
            };
            self.read_parameter_as_field(slot, owner, &field)?;
            fields.push(field);
        }
        let reads_lambda = self.body.instructions().any(
            |insn| matches!(insn, Insn::Field { op: GETFIELD, name, .. } if fields.iter().any(|field| name == field)),
        );
        for field in &mut self.fields {
            field.slot = place(field.slot).ok_or(unsupported("a malformed captured store"))?;
        }
        for entry in &mut self.body.nodes {
            if let Node::Insn(Insn::Var { slot, .. } | Insn::Iinc { slot, .. }) = entry {
                *slot = place(*slot).ok_or(unsupported(
                    "a constructor that reads a lambda other than to keep it",
                ))?;
            }
        }
        let mut locals = Vec::with_capacity(self.body.local_variables.len());
        for mut local in std::mem::take(&mut self.body.local_variables) {
            if let Some(slot) = place(local.slot) {
                local.slot = slot;
                locals.push(local);
            }
        }
        self.body.local_variables = locals;
        self.body.max_locals = max_locals;
        // A name two lambdas both capture (the call site's `this$0`) is one field, stored from the
        // first parameter that carries it; the later parameter stays in the descriptor unread.
        let mut slot = kept_end;
        for (name, desc) in recaptured {
            if !self.fields.iter().any(|field| field.name == *name) {
                self.fields.push(CapturedField {
                    name: name.clone(),
                    desc: desc.clone(),
                    slot,
                });
            }
            slot += descriptor_words(desc);
        }
        self.desc = format!(
            "({}{})V",
            arguments
                .iter()
                .enumerate()
                .filter(|(index, _)| !lambda_arguments.contains(index))
                .map(|(_, argument)| argument.as_str())
                .collect::<String>(),
            recaptured
                .iter()
                .map(|(_, desc)| desc.as_str())
                .collect::<String>()
        );
        Ok((fields, reads_lambda))
    }

    /// A name for the lambda passed as argument `argument` that no field the original body
    /// accesses has.
    fn unused_field_name(&self, argument: usize) -> String {
        let taken = |name: &str| {
            self.fields.iter().any(|field| field.name == name)
                || self.body.instructions().any(
                    |insn| matches!(insn, Insn::Field { name: accessed, .. } if accessed == name),
                )
        };
        let base = format!("$lambda${argument}");
        let mut name = base.clone();
        let mut ordinal = 0;
        while taken(&name) {
            ordinal += 1;
            name = format!("{base}${ordinal}");
        }
        name
    }

    /// Turn each read of the reference parameter at `slot` into `aload 0; getfield owner.field`.
    /// Any other use of the slot (a store, a wide access) is refused.
    fn read_parameter_as_field(
        &mut self,
        slot: u16,
        owner: &str,
        field: &str,
    ) -> Result<(), RegenerationError> {
        let mut at = 0;
        while at < self.body.nodes.len() {
            match &self.body.nodes[at] {
                Node::Insn(Insn::Var {
                    op: ALOAD,
                    slot: read,
                }) if *read == slot => {
                    self.body.nodes[at] = Node::Insn(Insn::Var { op: ALOAD, slot: 0 });
                    self.body.nodes.insert(
                        at + 1,
                        Node::Insn(Insn::Field {
                            op: GETFIELD,
                            owner: owner.to_string().into(),
                            name: field.to_string().into(),
                            desc: "Ljava/lang/Object;".to_string().into(),
                        }),
                    );
                    at += 2;
                }
                Node::Insn(Insn::Var { slot: used, .. } | Insn::Iinc { slot: used, .. })
                    if *used == slot =>
                {
                    return Err(RegenerationError::Unsupported(
                        "a constructor that uses a lambda's parameter other than to read it",
                    ));
                }
                _ => at += 1,
            }
        }
        // The parameter's local goes with the slot, as every lambda's does.
        Ok(())
    }

    /// The new constructor: a label, every captured field's store from its parameter, then the
    /// copied `body`, whose locals that started at its first label now start at the new one.
    pub(super) fn assemble(&self, new_class: &str, mut body: MethodNode) -> MethodNode {
        let old_start = match body.nodes.first() {
            Some(Node::Label(label)) => Some(*label),
            _ => None,
        };
        let start = body.new_label();
        let mut prologue = vec![Node::Label(start)];
        for field in &self.fields {
            prologue.push(Node::Insn(Insn::Var { op: ALOAD, slot: 0 }));
            prologue.push(Node::Insn(Insn::Var {
                op: load_opcode(&field.desc),
                slot: field.slot,
            }));
            prologue.push(Node::Insn(Insn::Field {
                op: PUTFIELD,
                owner: new_class.to_string().into(),
                name: field.name.clone().into(),
                desc: field.desc.clone().into(),
            }));
        }
        body.nodes.splice(0..0, prologue);
        if let Some(old_start) = old_start {
            for local in &mut body.local_variables {
                if local.start == old_start {
                    local.start = start;
                }
            }
        }
        body.desc = self.desc.clone();
        body
    }
}

/// The slots a value of type `desc` takes.
fn descriptor_words(desc: &str) -> u16 {
    if matches!(desc.as_bytes()[0], b'J' | b'D') {
        2
    } else {
        1
    }
}

/// `Type.getOpcode(ILOAD)` for a value of type `desc`.
fn load_opcode(desc: &str) -> u8 {
    match desc.as_bytes()[0] {
        b'J' => 0x16,
        b'F' => 0x17,
        b'D' => 0x18,
        b'L' | b'[' => ALOAD,
        _ => 0x15,
    }
}

/// Each parameter descriptor of the method descriptor `desc`.
fn argument_descriptors(desc: &str) -> Option<Vec<String>> {
    let inner = desc.strip_prefix('(')?.split_once(')')?.0;
    let bytes = inner.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        while bytes.get(at) == Some(&b'[') {
            at += 1;
        }
        match bytes.get(at)? {
            b'L' => at += inner[at..].find(';')? + 1,
            _ => at += 1,
        }
        out.push(inner[start..at].to_string());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: &str = "lib/LibKt$greeter$1";
    const STRING: &str = "Ljava/lang/String;";

    fn var(op: u8, slot: u16) -> Node {
        Node::Insn(Insn::Var { op, slot })
    }

    fn put(owner: &str, name: &str) -> Node {
        Node::Insn(Insn::Field {
            op: PUTFIELD,
            owner: owner.to_string().into(),
            name: name.to_string().into(),
            desc: STRING.to_string().into(),
        })
    }

    /// `<init>(String)` of `OWNER`: `stores`, then `super()` and `return`.
    fn constructor(stores: Vec<Node>) -> MethodNode {
        let mut node = MethodNode::new(0, "<init>", "(Ljava/lang/String;)V");
        node.nodes = stores;
        node.nodes.extend([
            var(ALOAD, 0),
            Node::Insn(Insn::Method {
                op: 0xb7,
                owner: "java/lang/Object".to_string().into(),
                name: "<init>".to_string().into(),
                desc: "()V".to_string().into(),
                interface: false,
            }),
            Node::Insn(Insn::Op(0xb1)),
        ]);
        node.max_locals = node.locals_top().max(2);
        node
    }

    fn prefix() -> [DeclaredCapture<'static>; 1] {
        [DeclaredCapture {
            name: "$prefix",
            desc: STRING,
        }]
    }

    fn extracted(stores: Vec<Node>) -> Result<Vec<CapturedField>, RegenerationError> {
        extract(
            &constructor(stores),
            OWNER,
            &prefix(),
            "(Ljava/lang/String;)V",
        )
        .map(|constructor| constructor.fields)
    }

    #[test]
    fn a_captured_parameter_store_moves_to_the_new_constructor() {
        let plan = extract(
            &constructor(vec![var(ALOAD, 0), var(ALOAD, 1), put(OWNER, "$prefix")]),
            OWNER,
            &prefix(),
            "(Ljava/lang/String;)V",
        )
        .expect("extracts");
        assert_eq!(
            plan.fields,
            [CapturedField {
                name: "$prefix".to_string(),
                desc: STRING.to_string(),
                slot: 1,
            }]
        );
        assert_eq!(plan.body.nodes, constructor(Vec::new()).nodes);
    }

    #[test]
    fn recaptured_parameters_shift_the_constructor_local_frame() {
        let call = "(Ljava/lang/String;)V";
        let mut original = constructor(vec![
            var(ALOAD, 0),
            var(ALOAD, 1),
            put(OWNER, "$prefix"),
            Node::Insn(Insn::Op(0x09)), // lconst_0
            var(0x37, 2),               // lstore
            var(0x16, 2),               // lload
            Node::Insn(Insn::Op(0x58)), // pop2
        ]);
        original.max_locals = 4;
        let mut plan = extract(&original, OWNER, &prefix(), call).expect("extracts");
        let captures = [
            ("$text".to_owned(), STRING.to_owned()),
            ("$count".to_owned(), "J".to_owned()),
        ];
        plan.inline_lambdas(OWNER, call, &[0], &captures)
            .expect("replaces a lambda with its three capture words");

        assert_eq!(plan.desc, "(Ljava/lang/String;J)V");
        assert_eq!(plan.body.max_locals, 6);
        assert_eq!(
            plan.body.nodes[..4],
            [
                Node::Insn(Insn::Op(0x09)),
                var(0x37, 4),
                var(0x16, 4),
                Node::Insn(Insn::Op(0x58)),
            ]
        );
    }

    #[test]
    fn lambdas_recapturing_one_name_share_its_field_from_the_first_parameter() {
        let declared = [
            DeclaredCapture {
                name: "$a",
                desc: STRING,
            },
            DeclaredCapture {
                name: "$b",
                desc: STRING,
            },
        ];
        let call = "(Ljava/lang/String;Ljava/lang/String;)V";
        let mut plan = extract(
            &constructor(vec![
                var(ALOAD, 0),
                var(ALOAD, 1),
                put(OWNER, "$a"),
                var(ALOAD, 0),
                var(ALOAD, 2),
                put(OWNER, "$b"),
            ]),
            OWNER,
            &declared,
            call,
        )
        .expect("extracts");
        let this = ("this$0".to_string(), "LC;".to_string());
        let (fields, reads_lambda) = plan
            .inline_lambdas(OWNER, call, &[0, 1], &[this.clone(), this])
            .expect("inlines");
        assert_eq!(fields, ["$a", "$b"]);
        assert!(!reads_lambda);
        assert_eq!(plan.desc, "(LC;LC;)V");
        assert_eq!(
            plan.fields,
            [CapturedField {
                name: "this$0".to_string(),
                desc: "LC;".to_string(),
                slot: 1,
            }]
        );
    }

    /// `<init>(Object, Object)` keeping only its second lambda in a field and invoking both.
    fn constructor_reading_lambdas() -> (Constructor, &'static str) {
        let declared = [DeclaredCapture {
            name: "$step",
            desc: STRING,
        }];
        let call = "(Ljava/lang/String;Ljava/lang/String;)V";
        let plan = extract(
            &constructor(vec![
                var(ALOAD, 0),
                var(ALOAD, 2),
                put(OWNER, "$step"),
                var(ALOAD, 1),
                Node::Insn(Insn::Op(0x57)),
                var(ALOAD, 2),
                Node::Insn(Insn::Op(0x57)),
            ]),
            OWNER,
            &declared,
            call,
        )
        .expect("extracts");
        (plan, call)
    }

    #[test]
    fn a_lambda_kept_in_a_field_takes_its_captured_values_before_one_only_read() {
        let (plan, call) = constructor_reading_lambdas();
        assert_eq!(plan.lambda_order(call, &[0, 1]).expect("orders"), [1, 0]);
        assert_eq!(plan.lambda_order(call, &[1, 0]).expect("orders"), [0, 1]);
    }

    #[test]
    fn every_read_of_a_lambdas_parameter_becomes_a_read_of_its_field() {
        let (mut plan, call) = constructor_reading_lambdas();
        let (fields, reads_lambda) = plan
            .inline_lambdas(OWNER, call, &[1, 0], &[])
            .expect("inlines");
        assert_eq!(fields, ["$step", "$lambda$0"]);
        assert!(reads_lambda);
        assert_eq!(plan.desc, "()V");
        let get = |name: &str| {
            Node::Insn(Insn::Field {
                op: GETFIELD,
                owner: OWNER.to_string().into(),
                name: name.to_string().into(),
                desc: "Ljava/lang/Object;".to_string().into(),
            })
        };
        assert_eq!(
            plan.body.nodes[..6],
            [
                var(ALOAD, 0),
                get("$lambda$0"),
                Node::Insn(Insn::Op(0x57)),
                var(ALOAD, 0),
                get("$step"),
                Node::Insn(Insn::Op(0x57)),
            ]
        );
    }

    #[test]
    fn a_captured_store_of_another_value_declines() {
        assert_eq!(
            extracted(vec![
                var(ALOAD, 0),
                Node::Insn(Insn::Op(0x01)),
                put(OWNER, "$prefix")
            ]),
            Err(RegenerationError::Unsupported(
                "a captured field its constructor does not store"
            ))
        );
    }

    #[test]
    fn a_captured_store_through_the_wrong_load_declines() {
        assert_eq!(
            extracted(vec![var(ALOAD, 0), var(0x15, 1), put(OWNER, "$prefix")]),
            Err(RegenerationError::Unsupported(
                "a captured field its constructor does not store"
            ))
        );
    }

    #[test]
    fn a_captured_named_store_on_another_class_declines() {
        assert_eq!(
            extracted(vec![
                var(ALOAD, 0),
                var(ALOAD, 1),
                put(OWNER, "$prefix"),
                var(ALOAD, 0),
                var(ALOAD, 1),
                put("lib/Other", "$prefix"),
            ]),
            Err(RegenerationError::Unsupported(
                "a constructor that accesses a captured field other than by storing its parameter"
            ))
        );
    }

    /// An initializer that reads the captured value back from `this` keeps the read: the copy
    /// declares the same field and stores it before the copied body runs.
    #[test]
    fn a_captured_field_read_from_this_stays_in_the_body() {
        let read = [
            var(ALOAD, 0),
            Node::Insn(Insn::Field {
                op: GETFIELD,
                owner: OWNER.to_string().into(),
                name: "$prefix".to_string().into(),
                desc: STRING.to_string().into(),
            }),
            Node::Insn(Insn::Op(0x57)),
        ];
        let mut stores = vec![var(ALOAD, 0), var(ALOAD, 1), put(OWNER, "$prefix")];
        stores.extend(read.clone());
        let plan = extract(
            &constructor(stores),
            OWNER,
            &prefix(),
            "(Ljava/lang/String;)V",
        )
        .expect("extracts");
        assert_eq!(plan.body.nodes, constructor(read.to_vec()).nodes);
    }

    #[test]
    fn a_captured_field_read_from_another_object_declines() {
        assert_eq!(
            extracted(vec![
                var(ALOAD, 0),
                var(ALOAD, 1),
                put(OWNER, "$prefix"),
                var(ALOAD, 1),
                Node::Insn(Insn::Field {
                    op: GETFIELD,
                    owner: OWNER.to_string().into(),
                    name: "$prefix".to_string().into(),
                    desc: STRING.to_string().into(),
                }),
                Node::Insn(Insn::Op(0x57)),
            ]),
            Err(RegenerationError::Unsupported(
                "a constructor that accesses a captured field other than by storing its parameter"
            ))
        );
    }

    #[test]
    fn a_captured_field_stored_twice_declines() {
        assert_eq!(
            extracted(vec![
                var(ALOAD, 0),
                var(ALOAD, 1),
                put(OWNER, "$prefix"),
                var(ALOAD, 0),
                var(ALOAD, 1),
                put(OWNER, "$prefix"),
            ]),
            Err(RegenerationError::Unsupported(
                "a captured field stored twice"
            ))
        );
    }
}

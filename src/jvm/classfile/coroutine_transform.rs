//! kotlinc's coroutine transformation of a named suspend function, run when its class is written.
//!
//! kotlinc's codegen emits a suspend function's body with each suspension point left between
//! `InlineMarker` calls, inlines into it, and only then hands the finished method to
//! `CoroutineTransformerMethodVisitor`, which builds the state machine over it. krusty does the
//! same: the emitter asks for the transformation when it adds the method, and it runs here, over
//! the finished body with every table attached, before the rest of kotlinc's bytecode rewrites.
//! What the state machine needs from its continuation class (the spill fields and `@DebugMetadata`)
//! is handed back to the emitter, which writes that class afterwards.

use super::constant_pool_queries::PoolLookup;
use super::method_rewrite::{BodyStage, MethodIdentity};
use super::ClassWriter;
use crate::jvm::bytecode_passes::coroutines::{
    transform_named_function, transform_suspend_lambda, CoroutineError, CoroutinePolicy,
    DebugMetadata, DeclaredSpillFields, NamedFunction, SpillField, SuspendLambda, Transformed,
};

/// A method the emitter asks the transformer to rewrite, and what the transformer needs about it
/// beyond its body (the rest of [`NamedFunction`] is the class's own).
#[derive(Clone, Debug)]
pub struct CoroutineRequest {
    /// The internal name of the function's continuation class, if it can have a state machine.
    pub continuation_class: Option<String>,
    /// The function's first line, used when a full coroutine state machine is generated.
    /// A synthetic tail-call wrapper can omit it.
    pub line_number: Option<u16>,
    /// The physical slot of the `$completion` parameter, as the emitter assigned it.
    pub completion_slot: u16,
    /// The internal name of the dispatch receiver the continuation's constructor takes, for a
    /// member function.
    pub dispatch_receiver: Option<String>,
    /// Set for a suspend lambda's `invokeSuspend`, whose class is the continuation: the spill fields
    /// the class declares for the lambda's parameters, by normalized descriptor with the highest
    /// index of each.
    pub suspend_lambda: Option<Vec<(String, usize)>>,
    /// The machine shape the reference release selects.
    pub policy: CoroutinePolicy,
}

/// What the transformation of one function found.
#[derive(Clone, Debug)]
pub enum CoroutineOutcome {
    /// A state machine: its continuation class declares these spill fields, in this order, and
    /// carries this `@DebugMetadata`.
    StateMachine {
        fields: Vec<SpillField>,
        debug_metadata: DebugMetadata,
    },
    /// Every suspension point is a tail call: no continuation class is written.
    TailCalls,
    /// The body could not be transformed; the class cannot be written correctly.
    Failed(String),
}

/// One transformed function, by its continuation class.
#[derive(Clone, Debug)]
pub struct TransformedCoroutine {
    pub continuation_class: String,
    pub outcome: CoroutineOutcome,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Coroutines {
    /// `(name index, descriptor index, request)` of each method to transform.
    requests: Vec<(u16, u16, CoroutineRequest)>,
}

impl ClassWriter {
    /// Ask for the method `name``desc`, already added, to be transformed into a state machine when
    /// the class is written.
    pub fn request_coroutine_transform(
        &mut self,
        name: &str,
        desc: &str,
        request: CoroutineRequest,
    ) {
        let (name, desc) = (self.cp.utf8(name), self.cp.utf8(desc));
        self.coroutines.requests.push((name, desc, request));
    }

    /// Transform a generated suspend overload that can only tail-call its default stub.
    pub fn request_tail_call_transform(&mut self, name: &str, desc: &str, completion_slot: u16) {
        self.request_coroutine_transform(
            name,
            desc,
            CoroutineRequest {
                continuation_class: None,
                line_number: None,
                completion_slot,
                dispatch_receiver: None,
                suspend_lambda: None,
                policy: CoroutinePolicy {
                    lambda_checks_unprotected_result_once: false,
                    wraps_tail_call_continuations: true,
                },
            },
        );
    }

    /// Transform every requested method in place.
    pub(super) fn transform_coroutines(
        &mut self,
        failures: &mut Vec<String>,
    ) -> Vec<TransformedCoroutine> {
        let mut coroutines = Vec::new();
        for (name, desc, request) in std::mem::take(&mut self.coroutines.requests) {
            let result = self.transform_coroutine(name, desc, &request);
            if let Some(continuation_class) = request.continuation_class {
                let outcome = result.unwrap_or_else(CoroutineOutcome::Failed);
                crate::trace_compiler!(
                    "suspend",
                    "transformed {continuation_class} -> {outcome:?}"
                );
                coroutines.push(TransformedCoroutine {
                    continuation_class,
                    outcome,
                });
            } else if let Err(failure) = result {
                let name = self.cp.utf8_value(name).expect("a reserved method name");
                let desc = self
                    .cp
                    .utf8_value(desc)
                    .expect("a reserved method descriptor");
                failures.push(format!("{}.{name}{desc}: {failure}", self.internal_name));
            }
        }
        coroutines
    }

    fn transform_coroutine(
        &mut self,
        name: u16,
        desc: u16,
        request: &CoroutineRequest,
    ) -> Result<CoroutineOutcome, String> {
        let index = self
            .methods
            .iter()
            .position(|method| method.name == name && method.desc == desc)
            .ok_or("the method to transform was never added")?;
        let method = &self.methods[index];
        let bytes = method.code.as_deref().ok_or("the method has no body")?;
        let source = method
            .rewrite_source
            .as_deref()
            .ok_or("the method has no rewrite source")?;
        let (access, method_name, method_desc) =
            (source.access, source.name.clone(), source.desc.clone());
        let pool = PoolLookup::new(&self.cp, &self.bootstrap_methods);
        let node = self
            .finished_node(method, source, bytes, &pool)
            .ok_or("the finished body cannot be read")?
            .node;
        let source_file = self
            .source_file
            .clone()
            .ok_or("the transformed source method has no SourceFile identity")?;
        let owner = self.internal_name.clone();
        if let Some(declared) = &request.suspend_lambda {
            let declared_spill_fields: Vec<DeclaredSpillFields> = declared
                .iter()
                .map(|(descriptor, max_index)| DeclaredSpillFields {
                    descriptor,
                    max_index: *max_index,
                })
                .collect();
            let lambda = SuspendLambda {
                class: &owner,
                source_file: &source_file,
                line_number: request
                    .line_number
                    .ok_or("a suspend lambda's invokeSuspend has no declaration line")?,
                declared_spill_fields: &declared_spill_fields,
                checks_unprotected_result_once: request
                    .policy
                    .lambda_checks_unprotected_result_once,
            };
            let machine =
                transform_suspend_lambda(node, &lambda).map_err(|error| describe(&error))?;
            // The lambda's class is its continuation: it declares the spill fields ahead of its own,
            // and its `@DebugMetadata` leads its annotations, as kotlinc writes them. kotlinc's
            // transformer visits both as it writes `invokeSuspend`, so the pool entries they name lead
            // the transformed body's.
            self.cp.start_noting();
            for (position, field) in machine.layout.fields.iter().enumerate() {
                self.add_leading_field(position, 0, &field.name, &field.descriptor);
            }
            self.lead_with_debug_metadata(&machine.debug_metadata);
            // The method node replays `visitParameter` after the transformer: its names follow.
            for &(name, _) in &self.methods[index].method_parameters {
                if name != 0 {
                    self.cp.noting(name);
                }
            }
            let leading = self.cp.take_noted();
            let outcome = CoroutineOutcome::StateMachine {
                fields: machine.layout.fields,
                debug_metadata: machine.debug_metadata,
            };
            self.install_transformed(index, access, &method_name, &method_desc, machine.method)?;
            if let Some(source) = self.methods[index].rewrite_source.as_mut() {
                source.transformed_leading = leading;
            }
            return Ok(outcome);
        }
        let function = NamedFunction {
            owner: &owner,
            continuation_class: request.continuation_class.as_deref(),
            source_file: &source_file,
            line_number: request.line_number,
            completion_slot: request.completion_slot,
            dispatch_receiver: request.dispatch_receiver.as_deref(),
            wraps_tail_call_continuations: request.policy.wraps_tail_call_continuations,
        };
        let mut transformed =
            transform_named_function(node, &function).map_err(|error| describe(&error))?;
        if matches!(transformed, Transformed::TailCalls(_)) {
            // A body that needs no state machine has no resumption to re-enter the closing line at
            // a join behind a branch that cannot fall through: it keeps the entries codegen wrote.
            let rejoins = source.builder.closing_rejoin_pcs();
            if bytes == source.builder.bytes && !rejoins.is_empty() {
                let node = self
                    .finished_node_without_lines(method, source, bytes, &pool, rejoins)
                    .ok_or("the finished body cannot be read")?
                    .node;
                transformed =
                    transform_named_function(node, &function).map_err(|error| describe(&error))?;
            }
        }
        let (node, outcome) = match transformed {
            Transformed::TailCalls(node) => (*node, CoroutineOutcome::TailCalls),
            Transformed::StateMachine(machine) => (
                machine.method,
                CoroutineOutcome::StateMachine {
                    fields: machine.layout.fields,
                    debug_metadata: machine.debug_metadata,
                },
            ),
        };
        self.install_transformed(index, access, &method_name, &method_desc, node)?;
        if let (CoroutineOutcome::StateMachine { .. }, Some(continuation_class)) =
            (&outcome, &request.continuation_class)
        {
            // kotlinc generates the state machine's continuation class from this class, which
            // lists it, although only the transformer's raw instructions construct it.
            self.class_ref(continuation_class);
        }
        Ok(outcome)
    }

    /// Declare a field at `position`, ahead of the fields declared so far (a suspend lambda's
    /// spill fields, which the coroutine transformer adds after the class's own).
    fn add_leading_field(&mut self, position: usize, access: u16, name: &str, desc: &str) {
        let n = self.cp.utf8(name);
        let d = self.cp.utf8(desc);
        self.fields.insert(
            position,
            super::FieldInfo {
                access,
                name: n,
                desc: d,
                signature: None,
                const_value: None,
                visible_anns: Vec::new(),
                invisible_anns: Vec::new(),
                deprecated: false,
            },
        );
    }

    /// Replace method `index` with its transformed body, then run kotlinc's optimizer over it, as
    /// kotlinc's visitor chain hands the transformer's method on. A body whose inline calls saved
    /// the operand stack (see [`super::inline_call_stacks`]) is installed the same way.
    pub(super) fn install_transformed(
        &mut self,
        index: usize,
        access: u16,
        method_name: &str,
        method_desc: &str,
        node: crate::jvm::method_node::MethodNode,
    ) -> Result<(), String> {
        // The transformed body's constants intern here; the class's pool layout later places them
        // where kotlinc's writer interns them when the transformed method is visited.
        let interned_after = self.cp.slot_count();
        // kotlinc's transformer rewrites the generated method node with raw ASM, so its own
        // references never pass through the type mapper. Re-encoding copies them: a reference the
        // class's code named stays mapped, one only inlined code named stays copied.
        let assembled = self
            .copying(|writer| node.assemble(writer))
            .map_err(|error| format!("the transformed body does not assemble: {error:?}"))?;
        let lvt = assembled
            .local_variables
            .iter()
            .map(|local| {
                (
                    self.cp.utf8(&local.name),
                    self.cp.utf8(&local.desc),
                    local.slot,
                    Some(local.start_pc),
                    Some(local.length),
                )
            })
            .collect();
        let method = &mut self.methods[index];
        method.max_stack = assembled.max_stack;
        method.max_locals = assembled.max_locals;
        method.code = Some(assembled.code);
        method.exceptions = assembled.exception_table;
        method.lnt = assembled.line_numbers;
        method.lvt = lvt;
        method.implicit_void_return_pc = None;
        // The rewrites for emitted bodies read the emitter's labels, which the transformed body no
        // longer lays out as.
        let source = method.rewrite_source.take();
        // kotlinc's optimizer takes the transformer's method, as its visitor chain hands it on.
        let identity = MethodIdentity {
            access,
            name: method_name,
            desc: method_desc,
        };
        // A body kept for inlining only had its inline calls' stacks saved: it stays unoptimized.
        let stage = match &source {
            Some(source) if source.builder.kept_for_inlining => BodyStage::KeptForInlining,
            _ => BodyStage::Transformed,
        };
        if let Some(optimized) = self.optimized_interning(index, identity, node, stage) {
            self.methods[index].take_rewritten(optimized);
        }
        let interned = interned_after + 1..self.cp.slot_count() + 1;
        self.methods[index].rewrite_source = source.map(|mut source| {
            source.transformed = Some(interned);
            source
        });
        Ok(())
    }
}

fn describe(error: &CoroutineError) -> String {
    format!("the coroutine transformation failed: {error:?}")
}

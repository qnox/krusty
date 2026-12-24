# How facts travel between phases

The checker, common lowering and each backend hand facts to the next phase. Today most of those
facts travel in sparse side tables: `TypeInfo` holds about 70 maps keyed by an AST expression or a
source span, and `IrFile` holds about 150 tables keyed by an expression or function id. A table is
a promise every later transform has to keep. When a pass clones, wraps, relocates or specializes an
expression, it must remember every table that names that expression, and a forgotten one drops the
fact without any error. That is where most "Preserve X" and "Keep Y" fixes come from.

This document says where a fact lives instead, and how the existing tables migrate.

## Where a fact lives

1. **Node facts live on the node.** Every common-IR expression has a source position (start and
   end), a checked type and an origin, the way kotlinc's `IrElement` carries `startOffset`,
   `endOffset`, `type` and `origin`. `IrFile::add_expr` writes them with the node, so a node
   without them cannot be built, and a structural copy carries them because it copies the node.
   The roles lowering records today as membership sets (`safe_calls`, `null_guards`,
   `negations`, `short_circuits`, `postfix_updates`, `written_casts`, the `when` and elvis
   provenance, and so on) are values of one origin enum on the node, like kotlinc's
   `IrStatementOrigin`.
2. **Operation facts live in the operation's payload.** What the checker selected for a call,
   construction or property operation (declared parameters and result, dispatch class, inline
   modifiers, reified and inline type arguments, suspend result, the selected constructor) is part
   of that `IrExpr` variant. A representation wrapper that moves the operation below itself moves
   the payload with it, so nothing has to list which facts "identify the operation".
3. **Declaration facts live on the declaration.** Facts keyed by a function id (`fn_*`,
   `lambda_*`, `*_fns`, `signatures`) belong on `IrFunction`, and class facts on `IrClass`.
4. **Backend realization facts live in the backend.** A table a backend writes for its own physical
   representation (the `jvm_*` and value-class realization tables) has an owning backend module
   and moves out of `IrFile` into that backend's realization state. It is the only kind of side
   table that remains, and it declares how a copy treats it.
5. **The checker builds the checked tree.** The FIR builder walks the AST a second time and reads
   the checker's decisions back from `TypeInfo`. The target is that the checker writes checked FIR
   nodes with their selected callable and type directly, file by file, and `TypeInfo`'s per-node
   maps disappear with that rebuild. This is the frontend half of the same rule and lands with the
   resolution-engine work (`docs/RESOLUTION_ENGINE.md`).

Sparse tables are still right for facts that genuinely exist for few nodes and belong to one
owner. They are wrong for facts every node of a kind has, and for facts that must survive copies.

## The guard: every `IrFile` field is classified

`src/ir/expression_copy.rs` destructures `IrFile` without a rest pattern. Each field is named once,
as a fact a copy of an expression inherits, as an expression fact a copy does not inherit (with
the reason), or as a file, declaration or class table. A new field does not compile until its
author makes that decision, and `deny(unused_variables)` fails the build when a field named as
inherited is not copied. A field that holds tables of its own (`GeneratedLineMarks`,
`InlineExpansions`, `IrWhenFacts`, …) implements `InheritedFacts` in its owning module with the
same exhaustive destructuring. `TypeInfo` needs no counterpart: nothing clones or renumbers AST
expressions, so its failure mode is the read-back seam in item 5, not a forgotten copy.

The classification also documents what remains to migrate: every table in the inherited group is
a node, operation or declaration fact by the rule above.

## Migration order

Each step is a small PR that moves one table family onto nodes or payloads, deletes the tables and
every hand-written copy of them, and keeps box and the corpus green. The order follows how often a
family was patched in the 30 days before 1 Nov 2026 (commits touching it under `src/`):

| Step | Family | Tables | Commits |
|------|--------|--------|---------|
| 1 | Source positions | `expr_source_lines`, `expr_end_lines`, `expr_lines`, `kept_start_lines`, `positionless` and the other generated line marks | 64 |
| 2 | Checked types | `logical_types`, `physical_types`, `deferred_local_types` | 77 |
| 3 | Call selections | `call_declared_ret`, `call_declared_params`, `dispatch_classes`, `ext_call_source_receiver`, `reified_call_subst`, `inline_call_type_arguments`, `call_inline_modifiers`, `construction_*`, `suspend_calls`, … | 44 |
| 4 | Origins and roles | `fir_origins`, the role sets above, `whens` | 47 |
| 5 | Declaration facts | the `fn_*`, `lambda_*` and `*_fns` tables | — |

Step 1 is split in two. First, `expr_source_lines` and `expr_end_lines` become one
`IrNodePosition` per node (`src/ir/node_positions.rs`), read and written through `IrFile`
accessors and copied as part of the node by every copy site. Behavior is unchanged: a node has the
same lines it had in the maps. Second, lowering gives every node it builds for a FIR expression
that expression's position, as fir2ir does, and the JVM backend decides by node kind where a line
begins instead of by which nodes happen to carry a line. That second half changes line tables, so
it lands together with the JVM line-marking work.

Lowering's half lives in `src/fir_lower/node_positions.rs`. Once a FIR expression or statement is
lowered, every node built for it that nothing settled yet takes its start, source and end lines.
A node an inner expression built keeps that expression's position, a copy keeps its source's even
when that is none, code an external inline body expands to keeps only the lines the expansion
gave it, and a node a body builds outside any expression has none. Settling is a lowering-time
mark on the position column, not a fact a later phase reads.

Step 2 follows the same shape: `logical_types` and `physical_types` become one `IrNodeTypes` per
node (`src/ir/node_types.rs`). Views that borrow the types beside other parts of the file (the JVM
value-class representation context) borrow the node type column, and passes that rewrite every
type (classifier renaming, specialization) go through `IrFile::rewrite_types` and the per-node
accessors. `deferred_local_types` stays a sparse table: it holds a declaration's type before
specialization, which only deferred locals have.

Step 5 uses the same column shape, here parallel to `IrFile::functions`. `fn_decl_lines`,
`fn_sig_lines`, `fn_close_lines`, `fn_end_lines` and `fn_signature_offsets` become one
`IrFunctionPosition` per function (`src/ir/function_positions.rs`). A function copy takes the
whole value, so the copy sites (the implementation copy in `ir/clone.rs`, the specialized-copy
pass in metadata handoff, the suspend-impl split) no longer list the tables. A column keyed by
`FunId` rather than a field of `IrFunction` keeps each function's facts in one value without
editing every site that builds an `IrFunction`. The `fn_*` families join it the same way: `fn_params`, `fn_declared_spellings`, `fn_source_names`,
`fn_return_value_statuses`, `fn_debug_locals`, `fn_source_order`, `fn_continuation_ordinal` and
`fn_contracts` are one `FunctionFacts` per function (`src/ir/function_facts.rs`), and a function copy
takes what its source states through `IrFile::inherit_function_facts`.
The declared parameter facts (`fn_param_declared_nullable`, `fn_param_annotations`,
`fn_param_no_infer`, `fn_varargs`, `fn_context_counts`) are one `IrDeclaredParameters` per function
(`src/ir/declared_parameters.rs`). A pass that reshapes a function's parameters (the inline capture
transfer, the suspend-impl split) cuts and splices that value through its own operations, so the
per-parameter lists stay parallel without each site naming them.

Positions come first although types were patched more often, because positions are what the JVM
line-number work is waiting on: once every node has offsets, kotlinc's line-marking rule is ported
once instead of per construct. Each step also deletes its tables from the other hand-written copy
sites (`jvm/operation_relocation.rs`, `jvm/external_calls/arguments.rs`, `jvm/ranges.rs`,
`fir_lower/inlining::specialize_recorded_facts`), which today each keep their own list.

## The JVM line rule

kotlinc 2.4.21 decides every `LineNumberTable` entry in one place, from IR node kinds and offsets
(`compiler/ir/backend.jvm/codegen/src/org/jetbrains/kotlin/backend/jvm/codegen/`):

- `LineNumberMapper.markLineNumber` (`LineNumberMapper.kt:30-42`) maps the node's start or end
  offset to a line, writes nothing for a negative offset or inside a no-line-number scope, and
  writes `visitLineNumber(line, newLabel)` only when the line differs from `lastLineNumber`. The
  dedupe is against the last line marked, not against a pc. Entries at one offset are reduced
  later, by label normalization; last wins.
- Kinds that mark their start before their operands (`ExpressionCodegen.kt`): `IrGetValue` (743),
  `IrConst` (897, with a `nop` for a Boolean), `IrGetField`/`IrSetField` (809, and again before
  `putfield`, 832), `IrWhen` (1011, with a `nop` for a source `when`), `IrThrow` (1448), `IrTry`
  (1277), `IrBreak`/`IrContinue` (1258, then a `nop`), `IrConstructorCall` (694, again before
  `invokespecial`, 700), `IrDelegatingConstructorCall` (664, again at 677), an intrinsic call (504)
  and a suspend call (516).
- Kinds that mark after their operands: a call marks before its `invoke*` (546-548); `IrReturn` after
  its value and any `finally` (1000); `IrVariable` marks its initializer's start after the
  initializer, then its own start before the store (724-726; 733 without an initializer). A
  temporary fir2ir declares for a value (`createTemporaryVariable`: a `when` subject, a safe call's
  receiver, a call operand stored to keep evaluation order) is built at that value's offsets, and
  so is an implicit conversion of a value; lowering gives both the value's position
  (`value_temporary`, `settle_positions_of`), and the store marks the declaration's own source
  line. `IrSetValue` marks its value's start
  first and its own before the store (883-890). Loop conditions mark their start (1132, 1176,
  1193); a catch clause marks at its handler (1314); a constant branch condition marks
  its start on a `nop` (1037).
- Kinds that mark nothing: blocks and statement containers (481-499; only a `SYNTHESIZED_INIT_BLOCK`
  marks its start and end with `nop`s, 413-431), type operators (1069), string concatenation (1459)
  and loops themselves. There is no statement mark: a statement's first line comes from the first
  node inside it that marks.
- Ends: a body that does not end in `IrReturn` marks the function's end offset, or a primary
  constructor's start, and a `nop`, except in `<clinit>` (`setExtraLineNumberForVoidReturningFunction`,
  256-266). A `finally` copy on the normal path marks the finally block's end before its `goto`
  (1415); the catch-all handler marks the finally block's first statement (1347).
- No-line-number scopes: `@JvmOverloads` wrappers (251), destructured lambda parameter variables
  (720), the `$$delegatedProperties` initializer (855), finally copies generated for an inline
  call in such a scope (`IrSourceCompilerForInline.kt:124`).
- Inline calls: the call site line is `lastLineNumber` (`IrInlineCodegen.kt:327`). After the body,
  `markLineNumberAfterInlineIfNeeded` (`LineNumberMapper.kt:62-74`, from `IrInlineCodegen.kt:74`)
  writes the last line again inside a condition or a no-line-number scope, and otherwise resets
  `lastLineNumber` so the next mark is written even for the same line.

krusty instead marks each expression's line where its emission starts, statement roots from
`statement_line`, and restores a call's line at its dispatch (`dispatch_line`). Because the order
differs from kotlinc's, the line builder carries compensations for it: withdrawn, deferred,
retained, kept and occupied marks, value boundaries and operand withdrawal. Synthetic method
bodies (accessors, bridges, default stubs, `$jvmStatic`/DefaultImpls forwarders, constructors) are
written directly as bytecode, each with its own marks from the `fn_*`, `ctor_*`, `prop_decl_lines`
and `primary_ctor_lines` tables, where kotlinc builds IR with the declaration's offsets.

The port is one module, `crates/krusty-jvm/src/line_numbers.rs`, over the mapper in
`src/jvm/classfile/line_numbers/mapper.rs`, which already owns `lastLineNumber`, the no-line-number
scope and the after-inline reset. The module gives each kotlinc mark site one entry point taking
only the node's kind and its `source_line`/`end_line`: `line_numbers/sites.rs` has the sites that
write an anchor (a Boolean `visitConst`, a source `visitWhen`, `visitBreakContinue`, `visitTry`),
and the rest of the groups above follow. Emission calls it where kotlinc's visitor does. It
replaces `mark_expression_start`, `mark_statement`, `mark_dispatch_line` and the compensations in
`classfile/line_numbers.rs`, which keeps only the table and label normalization. It can land only
once every node has its FIR expression's position: until then a receiver or operand without one
leaves its line to the statement mark, and a call marked only at its dispatch would lose it.
`statement_line` is then deleted. Synthetic bodies follow when lowering builds them as IR with
their declaration's positions; their `mark_line` calls and declaration line tables go with them.

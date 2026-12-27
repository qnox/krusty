//! Writing a class copied from a compiled one, as kotlinc's `AnonymousObjectTransformer` does
//! through ASM: each declaration is interned when it is visited, in the order the transformer
//! visits it, rather than in the order kotlinc's `ClassCodegen` writes a class of its own.

use std::rc::Rc;

use super::inner_classes::InnerClassTable;
use super::method_rewrite::BodyStage;
use super::pool_layout::Unnamed;
use super::{u2, ClassWriter, FieldInfo, MethodInfo};
use crate::jvm::bytecode_passes::descriptors;
use crate::jvm::bytecode_passes::pipeline::{self, Outcome, PassContext};
use crate::jvm::bytecode_passes::redundant_boxing::ValueClassDescriptors;
use crate::jvm::class_node::{Annotation, ClassMethod, ElementValue, FieldNode};
use crate::jvm::method_node::{AssembleError, Constant, MethodNode};
use crate::jvm::source_map::SourceMap;

/// Why a declaration could not be copied as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyError {
    /// The declaration carries something this writer does not write.
    Unsupported(&'static str),
    /// The body does not lay out.
    Assemble(AssembleError),
}

const ACC_STATIC: u16 = 0x0008;

impl ClassWriter {
    /// The value classes this class's code may box, which a class copied for its code shares.
    pub fn value_classes(&self) -> Rc<ValueClassDescriptors> {
        Rc::clone(&self.value_classes)
    }

    /// The quirks of the kotlinc release whose optimizer this class's passes reproduce, which a
    /// class copied for its code shares.
    pub fn optimizer_quirks(&self) -> crate::kotlin_version::ReferenceProfile {
        self.optimizer_quirks
    }

    /// What the pool relayout does with an entry nothing names: a copied class, whose table keeps
    /// the rows as they were visited, keeps what its visits interned.
    pub(super) fn unnamed_entries(&self) -> Unnamed {
        match &self.inner_class_table {
            InnerClassTable::Visited => Unnamed::Kept,
            InnerClassTable::Referenced(_) => Unnamed::Dropped,
        }
    }

    /// Intern a `CONSTANT_NameAndType` (and its two names) where a visit introduces it.
    pub(crate) fn seed_name_and_type(&mut self, name: &str, desc: &str) {
        self.cp.name_and_type(name, desc);
    }

    /// `ClassVisitor.visitField`: the field's name, descriptor, signature and constant value intern
    /// here, then its annotations.
    pub(crate) fn add_copied_field(&mut self, field: &FieldNode) -> Result<(), CopyError> {
        if field.deprecated {
            return Err(CopyError::Unsupported("a deprecated field"));
        }
        let name = self.cp.utf8(&field.name);
        let desc = self.cp.utf8(&field.desc);
        let signature = field
            .signature
            .as_deref()
            .map(|signature| self.cp.utf8(signature));
        let const_value = field.value.as_ref().map(|value| self.constant(value));
        let visible_anns = self.copied_annotations(&field.visible_annotations);
        let invisible_anns = self.copied_annotations(&field.invisible_annotations);
        self.fields.push(FieldInfo {
            access: field.access,
            name,
            desc,
            signature,
            const_value,
            visible_anns,
            invisible_anns,
            deprecated: false,
        });
        Ok(())
    }

    /// The descriptor and signature of the field at `index` among those written, once the objects
    /// its type names are regenerated.
    pub(crate) fn retype_copied_field(
        &mut self,
        index: usize,
        desc: &str,
        signature: Option<&str>,
    ) {
        let desc = self.cp.utf8(desc);
        let signature = signature.map(|signature| self.cp.utf8(signature));
        let field = &mut self.fields[index];
        field.desc = desc;
        field.signature = signature;
    }

    /// `ClassVisitor.visitAnnotation` on the class.
    pub(crate) fn add_copied_class_annotation(&mut self, annotation: &Annotation, visible: bool) {
        let encoded = self.copied_annotation(annotation);
        if visible {
            self.runtime_annotations.push(encoded);
        } else {
            self.invisible_annotations.push(encoded);
        }
    }

    /// `ClassVisitor.visitMethod` followed by the method's body, as `MethodNode.accept` visits it:
    /// the declaration, its annotations, then the code and its local variables. The body then
    /// passes through kotlinc's method optimizations, which every class writer applies.
    pub fn add_copied_method(&mut self, method: &ClassMethod) -> Result<(), CopyError> {
        self.add_copied_method_at(method, BodyStage::Emitted)
    }

    /// [`Self::add_copied_method`] for the `$$forInline` copy kept beside a rebuilt state machine.
    /// A release that does not key the optimizer's mandatory-only rule on the method name runs
    /// only the mandatory passes over it, as it does over the body it was copied from.
    pub(crate) fn add_copied_kept_for_inlining_method(
        &mut self,
        method: &ClassMethod,
    ) -> Result<(), CopyError> {
        self.add_copied_method_at(method, BodyStage::KeptForInlining)
    }

    /// [`Self::add_copied_method`] for a body the coroutine transformer built: kotlinc's optimizer
    /// takes it as it takes any transformed suspend function.
    pub(crate) fn add_copied_transformed_method(
        &mut self,
        method: &ClassMethod,
    ) -> Result<(), CopyError> {
        self.add_copied_method_at(method, BodyStage::Transformed)
    }

    /// Declare the last copied method after the one before it. kotlinc writes the body of a
    /// `$$forInline` copy at once and the state machine built from it when its visitor ends, so
    /// the copy's constants precede the machine's though the machine is declared first.
    pub(crate) fn declare_last_method_after_previous(&mut self) {
        let last = self.methods.len();
        if last >= 2 {
            self.methods.swap(last - 2, last - 1);
        }
    }

    fn add_copied_method_at(
        &mut self,
        method: &ClassMethod,
        stage: BodyStage,
    ) -> Result<(), CopyError> {
        if !method.exceptions.is_empty() {
            return Err(CopyError::Unsupported("an Exceptions attribute"));
        }
        if method.annotation_default.is_some() {
            return Err(CopyError::Unsupported("an AnnotationDefault attribute"));
        }
        let name = self.cp.utf8(&method.name);
        let desc = self.cp.utf8(&method.desc);
        let signature = method
            .signature
            .as_deref()
            .map(|signature| self.cp.utf8(signature));
        // `visitParameter` precedes the annotations, so each name is interned before them.
        let method_parameters = method
            .parameters
            .iter()
            .map(|(name, access)| {
                (
                    name.as_deref().map_or(0, |name| self.cp.utf8(name)),
                    *access,
                )
            })
            .collect();
        let visible_anns = self.copied_annotations(&method.visible_annotations);
        let invisible_anns = self.copied_annotations(&method.invisible_annotations);
        let visible_param_anns =
            self.copied_parameter_annotations(&method.visible_parameter_annotations);
        let user_invisible_param_anns =
            self.copied_parameter_annotations(&method.invisible_parameter_annotations);
        if method.deprecated {
            self.deprecated_methods.insert((name, desc));
        }
        let mut info = MethodInfo {
            access: method.access,
            name,
            desc,
            max_stack: 0,
            max_locals: 0,
            code: None,
            implicit_void_return_pc: None,
            dropped_constant: false,
            rewrite_source: None,
            exceptions: Vec::new(),
            throws: Vec::new(),
            stackmap: None,
            signature,
            lnt: Vec::new(),
            source_map: None,
            dropped_lines: Vec::new(),
            lvt: Vec::new(),
            visible_anns,
            invisible_anns,
            param_anns: Vec::new(),
            visible_param_anns,
            user_invisible_param_anns,
            annotation_default: None,
            method_parameters,
        };
        let Some(node) = &method.code else {
            self.methods.push(info);
            return Ok(());
        };
        // kotlinc's optimizing method visitor buffers the body and optimizes it before any of its
        // constants reach the class's pool, so a constant only the original body used is not
        // interned at all. It optimizes the body once: the passes are not idempotent, and a second
        // run folds what the first left (an inline-only callee's stored receiver, whose `nop` the
        // first run's cleanup removed after its store/load analysis).
        let node = &self.optimized_before_writing(method, node, stage);
        let assembled = node.assemble(self).map_err(CopyError::Assemble)?;
        info.lvt = assembled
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
        info.max_stack = assembled.max_stack;
        info.max_locals = assembled.max_locals;
        info.code = Some(assembled.code);
        info.exceptions = assembled.exception_table;
        info.lnt = assembled.line_numbers;
        self.methods.push(info);
        let index = self.methods.len() - 1;
        self.intern_copied_frame_classes(index, &method.name, &method.desc);
        Ok(())
    }

    /// Intern the classes the stack map of the copied method `index` names, where kotlinc's writer
    /// computes the table: once the method's body is complete, before the next member.
    fn intern_copied_frame_classes(&mut self, index: usize, name: &str, desc: &str) {
        let method = &self.methods[index];
        let Some(code) = method.code.clone().filter(|code| !code.is_empty()) else {
            return;
        };
        let exceptions = method.exceptions.clone();
        let labels = super::stack_maps::table_labels(&method.lnt, &method.lvt, code.len());
        let body = super::stack_maps::Body {
            access: method.access,
            name,
            descriptor: desc,
            code: &code,
            exceptions: &exceptions,
            labels,
        };
        // A body the computation declines is caught when the class is finished.
        if let Ok(computed) = self.compute_frames(&body) {
            self.encode_frames(&body, &computed);
        }
    }

    /// `node`, the body of `method`, after kotlinc's optimizations; as it is when they decline it.
    fn optimized_before_writing(
        &self,
        method: &ClassMethod,
        node: &MethodNode,
        stage: BodyStage,
    ) -> MethodNode {
        let this = u16::from(method.access & ACC_STATIC == 0);
        let Some(arguments) = descriptors::argument_types(&method.desc) else {
            return node.clone();
        };
        let parameter_slots = this
            + arguments
                .iter()
                .map(|argument| descriptors::size(argument) as u16)
                .sum::<u16>();
        let context = PassContext {
            value_classes: &*self.value_classes,
            quirks: self.optimizer_quirks,
            parameter_slots,
            post_coroutine: stage == BodyStage::Transformed,
            kept_for_inlining: stage == BodyStage::KeptForInlining,
        };
        let mut optimized = node.clone();
        match pipeline::optimize(&mut optimized, &context) {
            Outcome::Changed { .. } => optimized,
            Outcome::Unchanged | Outcome::Declined => node.clone(),
        }
    }

    /// Give the class `map` as its source map, which the class then writes whatever it holds.
    pub(crate) fn set_source_map(&mut self, map: SourceMap) {
        self.source_map = map;
    }

    /// `AbstractClassBuilder.done(generateSmapCopyToAnnotation)`: the source file's name, then the
    /// source map's annotation copy, intern where the class is finished, ahead of every attribute
    /// name.
    pub(crate) fn intern_source_and_map(&mut self) {
        if let Some(source_file) = self.source_file.clone() {
            self.cp.utf8(&source_file);
        }
        if let Some(map) = self.source_map.render() {
            self.cp.source_map_annotation(&map);
        }
    }

    fn copied_parameter_annotations(
        &mut self,
        parameters: &Option<Vec<Vec<Annotation>>>,
    ) -> Vec<Vec<Vec<u8>>> {
        parameters
            .iter()
            .flatten()
            .map(|annotations| self.copied_annotations(annotations))
            .collect()
    }

    fn copied_annotations(&mut self, annotations: &[Annotation]) -> Vec<Vec<u8>> {
        annotations
            .iter()
            .map(|annotation| self.copied_annotation(annotation))
            .collect()
    }

    /// An `annotation` structure, its constants interned in `AnnotationWriter`'s order.
    fn copied_annotation(&mut self, annotation: &Annotation) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode_copied_annotation(&mut out, annotation);
        out
    }

    fn encode_copied_annotation(&mut self, out: &mut Vec<u8>, annotation: &Annotation) {
        let desc = self.cp.utf8(&annotation.desc);
        u2(out, desc);
        u2(out, annotation.values.len() as u16);
        for (name, value) in &annotation.values {
            let name = self.cp.utf8(name);
            u2(out, name);
            self.encode_copied_value(out, value);
        }
    }

    fn encode_copied_value(&mut self, out: &mut Vec<u8>, value: &ElementValue) {
        match value {
            ElementValue::Int(tag, value) => {
                out.push(*tag);
                let index = self.cp.integer(*value);
                u2(out, index);
            }
            ElementValue::Long(value) => {
                out.push(b'J');
                let index = self.cp.long(*value);
                u2(out, index);
            }
            ElementValue::Float(bits) => {
                out.push(b'F');
                let index = self.cp.float(f32::from_bits(*bits));
                u2(out, index);
            }
            ElementValue::Double(bits) => {
                out.push(b'D');
                let index = self.cp.double(f64::from_bits(*bits));
                u2(out, index);
            }
            ElementValue::String(text) => self.ev_str_kt(out, text),
            ElementValue::Enum(desc, constant) => {
                out.push(b'e');
                let desc = self.cp.utf8(desc);
                u2(out, desc);
                let constant = self.cp.utf8(constant);
                u2(out, constant);
            }
            ElementValue::Class(desc) => {
                out.push(b'c');
                let index = self.cp.utf8(desc);
                u2(out, index);
            }
            ElementValue::Annotation(annotation) => {
                out.push(b'@');
                self.encode_copied_annotation(out, annotation);
            }
            ElementValue::Array(values) => {
                out.push(b'[');
                u2(out, values.len() as u16);
                for value in values {
                    self.encode_copied_value(out, value);
                }
            }
        }
    }

    fn constant(&mut self, value: &Constant) -> u16 {
        crate::jvm::method_node::ConstantSink::constant(self, value)
    }
}

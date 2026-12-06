//! `@kotlin.NumericClass` classes: an `expect` class whose actualizations are numeric types.
//!
//! kotlinc converts a value between such a class and the builtin integer types its annotation
//! names, at the places a value meets an expected type: a call argument or extension receiver, a
//! variable's initializer or assigned value, and a returned or conditional result. The class and
//! its actualization are otherwise unrelated types, so the conversion never makes one a subtype of
//! the other.
//!
//! A conversion is never an exact fit. A candidate that needs one ranks below every candidate that
//! does not, and when two candidates fit equally a parameter of such a class is the more specific
//! one: `foo(SizeT)` over `foo(Int)`.

use super::*;

use crate::numeric_class::{class_converts_to_integer, integer_fits_into, is_builtin_integer};

impl Checker<'_> {
    /// The builtin types the `@kotlin.NumericClass` classifier of `ty` names as its actualizations,
    /// or `None` when `ty` is not such a class (or the release predates the annotation's meaning).
    pub(super) fn numeric_classes_convert(&self) -> bool {
        self.file.language.numeric_class_conversions
    }

    pub(super) fn numeric_class_actualizations(&self, ty: Ty) -> Option<Vec<Ty>> {
        if !self.numeric_classes_convert() {
            return None;
        }
        let classifier = ty.non_null().kotlin_class_internal()?;
        self.with_classifier_applied_annotations(
            classifier,
            crate::numeric_class::actualizations_of,
        )
    }

    /// Whether an extension declared on the builtin integer `declared` takes `receiver`, a
    /// `@kotlin.NumericClass` value every actualization of which fits into it.
    pub(super) fn numeric_class_receiver_converts(&self, receiver: Ty, declared: Ty) -> bool {
        !receiver.is_nullable()
            && !declared.is_nullable()
            && self
                .numeric_class_actualizations(receiver)
                .is_some_and(|actualizations| {
                    class_converts_to_integer(&actualizations, declared.canonical_semantic())
                })
    }

    /// The type a value assigned to a target of type `expected` has: `expected` when the value
    /// converts through a `NumericClass` (recording the selection), otherwise `actual`.
    pub(super) fn assigned_numeric_class_value(
        &mut self,
        expression: ExprId,
        actual: Ty,
        expected: Ty,
    ) -> Ty {
        if self.numeric_class_conversion(expression, actual, expected) {
            self.selected_numeric_class_conversions
                .insert(expression, expected);
            expected
        } else {
            actual
        }
    }

    /// Whether `expression`, of type `actual`, converts to the expected type `expected` as a
    /// numeric class value or as the builtin integer a numeric class actualizes: kotlinc's
    /// `isNumericConversionPossibleBetween`.
    ///
    /// An integer converts into a class when it fits into one of its actualizations; a literal fits
    /// by its value (`10` fits `Long`, and `Int`), as its integer literal type does. A class converts
    /// into a builtin integer when every one of its actualizations fits into it.
    pub(super) fn numeric_class_conversion(
        &self,
        expression: ExprId,
        actual: Ty,
        expected: Ty,
    ) -> bool {
        let (actual_class, expected_class) = (actual.non_null(), expected.non_null());
        if actual_class == expected_class {
            return false;
        }
        if let Some(actualizations) = self.numeric_class_actualizations(expected_class) {
            return !actual.is_nullable()
                && actualizations.iter().any(|&actualization| {
                    self.integer_fits_actualization(expression, actual, actualization)
                });
        }
        let canonical = expected_class.canonical_semantic();
        (!actual.is_nullable() || expected.is_nullable())
            && self
                .numeric_class_actualizations(actual_class)
                .is_some_and(|actualizations| class_converts_to_integer(&actualizations, canonical))
    }

    /// Whether the integer `expression` of type `actual` fits into `actualization`.
    fn integer_fits_actualization(
        &self,
        expression: ExprId,
        actual: Ty,
        actualization: Ty,
    ) -> bool {
        match self.integer_constant_type_for_expected(expression, Some(actualization)) {
            Some(literal) => literal == actualization,
            None => {
                let actual = actual.canonical_semantic();
                is_builtin_integer(actual) && integer_fits_into(actual, actualization)
            }
        }
    }
}

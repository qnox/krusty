//! Exact recognition of the exception-handling shape `Closeable.use` leaves in its body.

use super::*;

/// Match the complete `try { lambda(receiver) } catch { cause = t; throw t } finally {
/// receiver.cleanup(cause) }` template emitted for `Closeable.use`. The cleanup is physically
/// static, but its semantic extension kind is recovered separately from Kotlin metadata.
#[allow(clippy::too_many_arguments)]
pub(super) fn decode_cause_finally_cleanup<'a>(
    instructions: &'a [Insn],
    source_cp: &'a [C],
    offsets: &[usize],
    handlers: &[ExcEntry],
    receiver_slot: u16,
    lambda_slot: u16,
    first_local_slot: u16,
    invoke: usize,
) -> Option<(MethodTarget<'a>, &'a str)> {
    let cause_slot = first_local_slot;
    let result_slot = cause_slot.checked_add(1)?;
    let exception_slot = result_slot.checked_add(1)?;
    if invoke != 8 || instructions.len() != 34 || handlers.len() != 4 {
        return None;
    }
    if !exact_parameter_null_check(&instructions[..3], source_cp, lambda_slot)
        || !exact_plain(&instructions[3], 0x01)
        || stored_reference_local(&instructions[4]) != Some(cause_slot)
        || !exact_plain(&instructions[5], 0x00)
        || loaded_reference_local(&instructions[6]) != Some(lambda_slot)
        || loaded_reference_local(&instructions[7]) != Some(receiver_slot)
        || stored_reference_local(&instructions[9]) != Some(result_slot)
        || !exact_marker_one(&instructions[10..12], source_cp, "finallyStart")
        || loaded_reference_local(&instructions[12]) != Some(receiver_slot)
        || loaded_reference_local(&instructions[13]) != Some(cause_slot)
        || !exact_marker_one(&instructions[15..17], source_cp, "finallyEnd")
        || loaded_reference_local(&instructions[17]) != Some(result_slot)
        || !exact_plain(&instructions[18], 0xb0)
        || stored_reference_local(&instructions[19]) != Some(exception_slot)
        || loaded_reference_local(&instructions[20]) != Some(exception_slot)
        || stored_reference_local(&instructions[21]) != Some(cause_slot)
        || loaded_reference_local(&instructions[22]) != Some(exception_slot)
        || !exact_plain(&instructions[23], 0xbf)
        || stored_reference_local(&instructions[24]) != Some(exception_slot)
        || !exact_marker_one(&instructions[25..27], source_cp, "finallyStart")
        || loaded_reference_local(&instructions[27]) != Some(receiver_slot)
        || loaded_reference_local(&instructions[28]) != Some(cause_slot)
        || !exact_marker_one(&instructions[30..32], source_cp, "finallyEnd")
        || loaded_reference_local(&instructions[32]) != Some(exception_slot)
        || !exact_plain(&instructions[33], 0xbf)
    {
        return None;
    }
    let cleanup = inline::invoked_method(&instructions[14], source_cp)?;
    let repeated = inline::invoked_method(&instructions[29], source_cp)?;
    if cleanup != repeated
        || !matches!(instructions[14], Insn::Plain { op: 0xb8, .. })
        || !matches!(instructions[29], Insn::Plain { op: 0xb8, .. })
    {
        return None;
    }
    let pc = |index: usize| u16::try_from(*offsets.get(index)?).ok();
    let expected = [
        (pc(5)?, pc(10)?, pc(19)?, Some("java/lang/Throwable")),
        (pc(5)?, pc(10)?, pc(24)?, None),
        (pc(19)?, pc(24)?, pc(24)?, None),
        (pc(24)?, pc(25)?, pc(24)?, None),
    ];
    let matches_handlers =
        handlers
            .iter()
            .zip(expected)
            .all(|(handler, (start, end, target, caught))| {
                handler.start_pc == start
                    && handler.end_pc == end
                    && handler.handler_pc == target
                    && inline::caught_class(source_cp, handler.catch_type) == caught
            });
    let caught = inline::caught_class(source_cp, handlers.first()?.catch_type)?;
    (matches_handlers && caught == "java/lang/Throwable").then_some((cleanup, caught))
}

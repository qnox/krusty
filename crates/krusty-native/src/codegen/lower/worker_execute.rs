//! `Worker.execute(mode, producer, job)`: the stdlib body only throws, because a Kotlin/Native
//! compiler realizes the call. The runtime runs `producer` on the calling thread, queues the
//! function value `job` with its result on the worker, and answers the id of the future.

use super::{Unsupported, Value};
use krusty::types::Ty;

impl super::BodyLowering<'_, '_, '_> {
    pub(super) fn worker_execute(
        &mut self,
        dispatch_receiver: Option<u32>,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let (Some(worker), [mode, producer, job]) = (dispatch_receiver, args) else {
            return Err("a `Worker.execute` call with malformed operands".into());
        };
        let Some(worker_type) = self.checked_type(worker) else {
            return Err("a `Worker.execute` receiver without a checked type".into());
        };
        let Some(worker) = self.coerce(worker, worker_type)? else {
            return Err("a `Worker.execute` receiver of `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        let function = super::any();
        // The mode is ignored, but its expression is evaluated in argument order.
        if self.coerce(*mode, function)?.is_none() && !self.terminated {
            return Err("a `Worker.execute` mode of `Unit`".into());
        }
        if self.terminated {
            return Ok(None);
        }
        let Some(producer) = self.coerce(*producer, function)? else {
            return Err("a `Worker.execute` producer of `Unit`".into());
        };
        let Some(job) = self.coerce(*job, function)? else {
            return Err("a `Worker.execute` job of `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        self.runtime_call(
            "kt_worker_execute",
            &[Ty::Int, function, function],
            Ty::Int,
            &[worker, producer, job],
        )
    }
}

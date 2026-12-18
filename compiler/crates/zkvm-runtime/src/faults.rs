//! RT-5c — Error construction, throw/try/catch/finally control, annex C.2
//! pinned fault table, catchability split, and terminal limits.

use alloc::string::String;

use crate::values::ValueError;
use crate::{
    Runtime, Status, StringRef, MSG_ARRAY_BOUNDS, MSG_CALL_DEPTH_LIMIT, MSG_INTERNAL_FAULT,
    MSG_OUTPUT_LIMIT, MSG_R08, MSG_R17, MSG_R21, MSG_SHAPE_MISMATCH, MSG_STEP_LIMIT,
    MSG_STRING_BOUNDARY, MSG_MEMORY_LIMIT, MSG_CYCLE_BUDGET, MSG_ALLOC_SIZE_OVERFLOW,
};

/// The single builtin Error value (`name` always `"Error"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorValue {
    pub name: &'static str,
    pub message: String,
}

impl ErrorValue {
    pub fn new(message: impl Into<String>) -> Self {
        ErrorValue { name: "Error", message: message.into() }
    }
    pub fn pinned_message(&self) -> &str { &self.message }
}

/// Result of running a try block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TryOutcome {
    /// The block raised a catchable fault/throw; runtime state was restored to
    /// non-halted OK and the caught Error is returned.
    Caught(ErrorValue),
    /// A terminal limit/internal fault occurred; runtime remains halted with
    /// this status and cannot be caught.
    Terminal(Status),
}

/// Annex C.2 pinned fault messages byte-for-byte.
pub const R01_MESSAGE: &str = MSG_SHAPE_MISMATCH;
pub const R02_MESSAGE: &str = MSG_ARRAY_BOUNDS;
pub const R03_MESSAGE: &str = MSG_STRING_BOUNDARY;
pub const R08_MESSAGE: &str = MSG_R08;
pub const R17_MESSAGE: &str = MSG_R17;
pub const R21_MESSAGE: &str = MSG_R21;

pub fn r09_message(offset: usize) -> String {
    alloc::format!("{}{}", crate::MSG_R09_PREFIX, offset)
}

/// Statuses that are terminal (never catchable).
pub fn is_terminal_status(status: Status) -> bool {
    matches!(
        status,
        Status::StepLimit
            | Status::MemoryLimit
            | Status::CallDepthLimit
            | Status::OutputLimit
            | Status::InternalFault
    )
}

/// Faults/throws are catchable unless the runtime has a terminal limit status.
pub fn is_catchable_status(status: Status) -> bool {
    !is_terminal_status(status) && status != Status::Ok
}

impl Runtime {
    /// `new Error(message)` — `message` is read from runtime memory UTF-8.
    pub fn error_new(&mut self, message: StringRef) -> Result<ErrorValue, ErrorValue> {
        match self.read_str_bytes(message) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(s) => Ok(ErrorValue::new(s)),
                Err(_) => self.throw_error("runtime internal fault"),
            },
            Err(_) => self.throw_error("runtime internal fault"),
        }
    }

    pub fn error_new_from_str(&self, message: &str) -> ErrorValue {
        ErrorValue::new(message)
    }

    /// `throw new Error(...)`: halts UNCAUGHT unless intercepted by `run_try`.
    pub fn throw_error(&mut self, message: &str) -> Result<ErrorValue, ErrorValue> {
        let e = ErrorValue::new(message);
        self.halt_internal(Status::Uncaught, &e.message);
        // Return an error marker; callers that want the ErrorValue can use `run_try`.
        Err(e)
    }

    /// Run a `try` body. Catchable faults/throws are converted to a caught
    /// Error and the runtime returns to non-halted OK state; terminal limits
    /// stay halted and are reported as `TryOutcome::Terminal`.
    ///
    /// `finally` ordering is caller-controlled: this helper models the
    /// `try { body } catch (e) { catch } finally { fin }` control transfer so
    /// `fin` always runs after the try/catch stage (see tests).
    pub fn run_try<F, R, E>(&mut self, body: F) -> Result<R, TryOutcome>
    where
        F: FnOnce(&mut Runtime) -> Result<R, E>,
    {
        let result = body(self);
        match result {
            Ok(v) if !self.halted => Ok(v),
            Ok(_) => {
                let st = self.status;
                if is_terminal_status(st) {
                    Err(TryOutcome::Terminal(st))
                } else {
                    let msg = self.message.clone();
                    self.status = Status::Ok;
                    self.message.clear();
                    self.halted = false;
                    Err(TryOutcome::Caught(ErrorValue::new(msg)))
                }
            }
            Err(_) => {
                let st = self.status;
                if self.halted && is_terminal_status(st) {
                    return Err(TryOutcome::Terminal(st));
                }
                let msg = if self.halted && !self.message.is_empty() {
                    self.message.clone()
                } else {
                    String::from("runtime internal fault")
                };
                if self.halted || self.status != Status::Ok {
                    self.status = Status::Ok;
                    self.message.clear();
                    self.halted = false;
                }
                Err(TryOutcome::Caught(ErrorValue::new(msg)))
            }
        }
    }

    /// Run `catch` stage (if any) then `finally`; `finally` runs even when a
    /// terminal limit or uncaught propagated error is present.
    pub fn run_finally<F, R>(&mut self, fin: F) -> R
    where
        F: FnOnce(&mut Runtime) -> R,
    {
        fin(self)
    }

    /// Helper mirroring `try/catch/finally` with a caught Error passed to
    /// `catch`; `finally` always runs after catch or terminal propagation.
    pub fn run_try_catch_finally<F, C, Fin, R>(
        &mut self,
        body: F,
        mut catch: C,
        fin: Fin,
    ) -> Result<R, TryOutcome>
    where
        F: FnOnce(&mut Runtime) -> Result<R, ()>,
        C: FnMut(&mut Runtime, &ErrorValue) -> Result<R, TryOutcome>,
        Fin: FnOnce(&mut Runtime),
    {
        let outcome = self.run_try(body);
        let result = match outcome {
            Ok(v) => Ok(v),
            Err(TryOutcome::Caught(e)) => catch(self, &e),
            Err(TryOutcome::Terminal(st)) => Err(TryOutcome::Terminal(st)),
        };
        self.run_finally(fin);
        result
    }

    /// Enter a call frame; exceeding `max_call_depth` halts CALL_DEPTH_LIMIT.
    pub fn enter_call_frame(&mut self) -> Result<(), ()> {
        if self.halted {
            return Err(());
        }
        let next = self.call_depth.saturating_add(1);
        if next > self.max_call_depth {
            self.halt_internal(Status::CallDepthLimit, MSG_CALL_DEPTH_LIMIT);
            return Err(());
        }
        self.call_depth = next;
        Ok(())
    }

    pub fn leave_call_frame(&mut self) {
        if self.call_depth > 0 {
            self.call_depth -= 1;
        }
    }

    /// Convenience terminal limit check used by tests / embedding.
    pub fn trip_step_limit(&mut self) {
        self.halt_internal(Status::StepLimit, MSG_STEP_LIMIT);
    }
    pub fn trip_cycle_budget(&mut self) {
        self.halt_internal(Status::StepLimit, MSG_CYCLE_BUDGET);
    }
    pub fn trip_memory_limit(&mut self) {
        self.halt_internal(Status::MemoryLimit, MSG_MEMORY_LIMIT);
    }
    pub fn trip_allocation_overflow(&mut self) {
        self.halt_internal(Status::MemoryLimit, MSG_ALLOC_SIZE_OVERFLOW);
    }
    pub fn trip_output_limit(&mut self) {
        self.halt_internal(Status::OutputLimit, MSG_OUTPUT_LIMIT);
    }
    pub fn trip_internal_fault(&mut self) {
        self.halt_internal(Status::InternalFault, MSG_INTERNAL_FAULT);
    }

    /// Error message from a `ValueError` using the annex C.2 table.
    pub fn value_error_message(&self, e: &ValueError) -> String {
        e.message()
    }
}

# zkvm-runtime (F-RT)

Deterministic in-runtime library for zksandbox. RT-1 implements:

- `Runtime::enter(input_region)` / `runtime_entry` parsing the normative u64be
  layout `len(artifact)|artifact|len(input)|input|seed(32)|step_limit|run_memory_limit|max_cycles`
  once at step 0 and copying all fields out of the input region.
- `Memory64` bump allocator (`HEAP_START = 1024`, reserved address 0) bounded by
  `run_memory_limit`; pinned failures `memory limit exceeded` / `allocation size overflow`.
- Step counter (`charge_step`) at wasm-instruction boundaries and conservative
  software cycle counter (`charge_cycles` / `charge_op`) charged from the pinned
  table in `src/cycle.rs` against `max_cycles` (cycle-budget halt: `STEP_LIMIT` +
  `cycle budget exhausted`).
- All ten `Status` names, exit codes `0..9`, pinned messages, and canonical
  compact outcome document bytes (`outcome_document` / `Runtime::outcome_bytes`).

`src/cycle.rs` costs are conservative upper bounds for emitted RV64I trace cycles:
`mul64=256` (230 measured), `divrem64=800` (779 measured), f64 softfloat `2048`
(max 1688 measured), conversions `2048`, memory `64`, unknown `4096`.


## RT-2 additions

- `readInput()` / `__seed()` allocate runtime-memory strings (`StringRef` =
  `[u32 LE len][UTF-8 bytes]` in `Memory64`), seed is 64 lowercase hex and idempotent.
- Closed slot table `SlotName::{OutputWrite, CryptoSha256, OutboundRequest}` with
  literal-only `call_slot_literal`; unknown names return `SlotError::UnknownSlot`.
- `output.write` appends UTF-8 bytes in call order; `crypto.sha256` uses an
  in-runtime no_std SHA-256 and returns 64 lowercase hex; `outbound.request`
  validates JSON-shaped object args, serializes canonical JSON (integer-like key
  order first), and appends in call order.
- Non-JSON-shaped slot args (NaN/Infinity, wrong arity/type, non-object outbound)
  halt `UNCAUGHT` with the byte-exact R-17 message `slot argument is not JSON-shaped`.
- Tests in `tests/rt2.rs` cover the `vectors/slot` outputs (`first second`,
  seed idempotence, SHA-256("abc")), outbound ordering, R-17, and closed-table names.

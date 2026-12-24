use zkvm_runtime::gc::*;

fn r(n: u32) -> GcRef { GcRef(n) }
fn arr(n: u32) -> GcVal { GcVal::Array(r(n)) }

#[test]
fn roots_visit_exact_fixed_order_and_skip_uninitialized() {
    let mut roots = Roots::new();
    roots.push_frames(3);
    roots.set_frame_slot(1, Some(arr(1)));
    roots.push_operand(arr(2));
    roots.set_global(2, Some(arr(3)));
    roots.set_global(0, Some(arr(4)));
    roots.push_temporary(arr(5));
    roots.push_builtin_arg(arr(6));

    let mut seen = Vec::new();
    roots.visit_refs(|x| seen.push(x.0));
    // frame slots (index order, only initialized), operand stack, globals
    // (index order incl. gap), live temporaries, in-flight builtin args.
    assert_eq!(seen, vec![1, 2, 4, 3, 5, 6]);
    assert_eq!(roots.visit_count_for_test(), 6);
}

trait VisitCount { fn visit_count_for_test(&self) -> usize; }
impl VisitCount for Roots {
    fn visit_count_for_test(&self) -> usize {
        let mut n = 0;
        self.visit_refs(|_| n += 1);
        n
    }
}

#[test]
fn popped_and_cleared_slots_are_not_roots() {
    let mut roots = Roots::new();
    roots.push_frames(2);
    roots.set_frame_slot(0, Some(arr(1)));
    roots.set_frame_slot(1, Some(arr(2)));
    roots.clear_frame_slot(1);
    roots.pop_frames(1); // drops the trailing slot entirely
    roots.push_operand(arr(3));
    assert_eq!(roots.pop_operand(), Some(arr(3)));
    roots.push_operand(arr(4));
    roots.push_operand(arr(5));
    roots.clear_operand_at(0);
    roots.push_temporary(arr(6));
    assert_eq!(roots.pop_temporary(), Some(arr(6)));
    roots.push_builtin_arg(arr(7));
    assert_eq!(roots.pop_builtin_arg(), Some(arr(7)));

    let mut seen = Vec::new();
    roots.visit_refs(|x| seen.push(x.0));
    assert_eq!(seen, vec![1, 5]);

    // Re-pushing frames reuses cleared slots as uninitialized (None), never
    // retaining stale references from an earlier frame.
    roots.pop_frames(1);
    roots.push_frames(2);
    assert_eq!(roots.frame_slots.len(), 2);
    assert_eq!(roots.frame_slots, vec![None, None]);
    let mut seen = Vec::new();
    roots.visit_refs(|x| seen.push(x.0));
    assert_eq!(seen, vec![5]);
}

#[test]
fn primitive_values_are_not_root_references() {
    let mut roots = Roots::new();
    roots.push_operand(GcVal::Undefined);
    roots.push_operand(GcVal::Null);
    roots.push_operand(GcVal::Bool(true));
    roots.push_operand(GcVal::Number(1.0));
    roots.push_operand(GcVal::Str(GcRef::NONE));
    roots.push_operand(GcVal::Str(r(9)));
    let mut seen = Vec::new();
    roots.visit_refs(|x| seen.push(x.0));
    assert_eq!(seen, vec![9]);
}

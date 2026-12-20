//! Print probe circuit layout/constraint stats for the active P-09 feature.
use om_circuit::circuit::{FIELDS, Params, stats};

fn main() {
    let par = Params::default();
    let st = stats(&par);
    let max_rows = st.s1_rows.max(st.s2_rows);
    let rho = (usize::BITS - (max_rows - 1).leading_zeros()) as usize;
    println!(
        "{{\"log_cycles\":{},\"cycles\":{},\"nw\":{},\"used_bits\":{},\"direct_bits_per_cycle\":{},\"virtual_bits_per_cycle\":{},\"state_bits\":{},\"s1_rows\":{},\"s2_rows\":{},\"s1_rows_per_cycle\":{},\"s2_rows_per_cycle\":{},\"s1_nnz\":{},\"s2_nnz\":{},\"rho\":{},\"fields\":{}}}",
        par.log_cycles, par.cycles(), st.nw, st.used_bits, st.direct_bits_per_cycle,
        st.virtual_bits_per_cycle, st.direct_bits_per_instance_state, st.s1_rows, st.s2_rows,
        st.s1_rows_per_cycle, st.s2_rows_per_cycle, st.s1_nnz, st.s2_nnz, rho, FIELDS.len(),
    );
}

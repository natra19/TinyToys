use tt_core::perf::Unavailable;

use super::*;

#[test]
fn each_column_steps_at_its_thresholds() {
    let cases = [
        (Column::Cpu, [1.0, 5.0, 15.0, 40.0]),
        (
            Column::Memory,
            [100.0 * MIB, 500.0 * MIB, 1.5 * GIB, 4.0 * GIB],
        ),
        (Column::Io, [100.0 * KIB, MIB, 10.0 * MIB, 50.0 * MIB]),
        (Column::Gpu, [1.0, 10.0, 30.0, 70.0]),
    ];
    for (column, steps) in cases {
        assert_eq!(heat(column, Ok(0.0)), 0, "{column:?}");
        for (step, from) in (1..).zip(steps) {
            assert_eq!(heat(column, Ok(from)), step, "{column:?} at {from}");
            assert_eq!(heat(column, Ok(from * 0.999)), step - 1, "{column:?}");
        }
    }
}

#[test]
fn a_value_that_cannot_be_read_has_no_tint() {
    assert_eq!(heat(Column::Cpu, Err(Unavailable::Protected)), 0);
}

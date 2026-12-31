//! P-cores and E-cores of a processor with more than one kind of core.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreClass {
    /// The highest efficiency class.
    Performance,
    /// Every other class.
    Efficiency,
}

/// One logical processor; `group` and `number` are those of the PDH instance `group,number`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogicalProcessor {
    pub group: u16,
    pub number: u8,
    pub class: CoreClass,
}

/// Exists only for a processor with more than one class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreClasses {
    /// Ordered by group, then number: the order of `CpuSample::per_core`.
    pub processors: Vec<LogicalProcessor>,
    pub performance_cores: u32,
    pub efficiency_cores: u32,
}

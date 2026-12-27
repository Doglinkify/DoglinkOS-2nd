//! RISC-V task architecture glue.
//!
//! The common task subsystem remains x86_64-only until the RISC-V trap frame,
//! page-table, and context-switch support land in subsequent porting steps.
//! This module exists now so `crate::arch::task` remains the single static
//! architecture selection point.

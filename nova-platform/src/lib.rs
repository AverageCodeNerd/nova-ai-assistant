//! Narrow platform abstractions used by shared NOVA application logic.
//!
//! Platform decisions must stay inside this crate. Shared crates should call
//! these helpers rather than branching on the target operating system.

pub mod fs;
pub mod outbound;
pub mod paths;
pub mod startup;

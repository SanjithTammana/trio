//! What Trio knows about the agents on this computer: which are installed, how to start them, their limits and faults.

pub(crate) mod attach;
pub(crate) mod installed;
pub(crate) mod limits;
pub(crate) mod metered;
pub(crate) mod registry;
pub(crate) mod trouble;

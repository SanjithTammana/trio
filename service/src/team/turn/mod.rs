//! One turn of one agent: what it is told, what it reports, how it ends, and who goes on.

pub(crate) mod finish;
pub(crate) mod free;
pub(crate) mod guard;
pub(crate) mod hear;
pub(crate) mod limits;
#[cfg(test)]
mod nonsense;
pub(crate) mod prompt;
pub(crate) mod ready;
pub(crate) mod run;
pub(crate) mod stand;
pub(crate) mod steer;
pub(crate) mod steps;
pub(crate) mod words;

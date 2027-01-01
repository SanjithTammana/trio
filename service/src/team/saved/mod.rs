//! Files as they were and are: saved states, undo, and a chat's own copy.

pub(crate) mod carry;
pub(crate) mod changes;
pub(crate) mod clean;
pub(crate) mod compare;
pub(crate) mod copy;
pub(crate) mod hand;
pub(crate) mod keep;
#[cfg(test)]
mod model;
pub(crate) mod side;
pub(crate) mod snap;
#[cfg(test)]
mod tests;

//! Trio's own review: what a reviewer looks at, the problems it reports, and what becomes of each.
//!
//!   changes ──▶ scope ──▶ reviewer ──▶ findings ──▶ you: fix, or not a problem ──▶ the next review checks them
//!                 └──▶ scan (no agent needed) ──┘
//!
//! A finding is held against the change itself: one on a line nobody touched is refused, and nobody reviews their own work.

pub(crate) mod act;
pub(crate) mod find;
pub(crate) mod hunks;
pub(crate) mod rules;
pub(crate) mod scan;
pub(crate) mod scope;

/// Whether this role is there to review.
pub(crate) fn reviews(role: &str) -> bool {
    role.to_lowercase().contains("review")
}

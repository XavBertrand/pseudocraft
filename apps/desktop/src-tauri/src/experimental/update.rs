//! Updates of the portable build, from the official GitHub releases.
// The search step consumes this module; the expectation then fails and goes.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the update search is not written yet")
)]

mod manifest;

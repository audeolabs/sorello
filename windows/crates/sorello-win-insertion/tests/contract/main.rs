//! Contract tests for `sorello-win-insertion`, through its public API only. Everything the Win32 half does not
//! decide is here; what only Windows can show is in `VERIFICATION.md`.

mod clipboard_book;
mod clipboard_rules;
mod copy;
mod field_rules;
mod field_worker;
mod front_app;
mod gating;
mod inserter;
mod keys_and_plan;
mod panics;
mod privacy;
mod real_ticket;
mod support;

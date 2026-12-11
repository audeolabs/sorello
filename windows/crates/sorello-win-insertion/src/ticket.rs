//! What a transaction asks of its ticket. The session's [`InsertionTicket`] is the one the app uses; the trait lets
//! the contract tests hand the transaction a ticket that records when it was composed and finished.

use sorello_core::{Composed, Destination, InsertionOutcome, InsertionTicket};

/// One insertion as the session hands it over (ruling W12): it composes the text once the destination is known,
/// says whether the clipboard is to be put back, and hears the outcome.
pub trait Ticket: Send + 'static {
    /// Whether the clipboard is put back after the paste.
    fn restore_clipboard(&self) -> bool;
    /// What to insert, now that the destination is known. The transaction calls it exactly once, before anything
    /// is written.
    fn compose(&mut self, destination: &Destination) -> Composed;
    /// How the transaction ended, as soon as that is known. Every path through a transaction calls it exactly once.
    fn finish(self, outcome: InsertionOutcome);
}

impl Ticket for InsertionTicket {
    fn restore_clipboard(&self) -> bool {
        InsertionTicket::restore_clipboard(self)
    }

    fn compose(&mut self, destination: &Destination) -> Composed {
        InsertionTicket::compose(self, destination)
    }

    fn finish(self, outcome: InsertionOutcome) {
        InsertionTicket::finish(self, outcome);
    }
}

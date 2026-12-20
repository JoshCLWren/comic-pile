//! Per-phase timing for one Roll offer request (#7495).
//!
//! One structured summary line names every phase so a production log shows
//! where the fixed per-request cost sits: connection checkout, transaction
//! start/lock, the canonical Reading List snapshot, each projection read, the
//! face ranking, the durable write and the final metadata read.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    WriteCheckout,
    Begin,
    Lock,
    Inputs,
    Candidates,
    Frontiers,
    ExistingOffer,
    PendingRead,
    Die,
    Snooze,
    Reconcile,
    DeepCut,
    FinishHim,
    Draw,
    Persist,
    Commit,
    Metadata,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Phases {
    pub write_checkout_us: u64,
    pub begin_us: u64,
    pub lock_us: u64,
    pub inputs_us: u64,
    pub candidates_us: u64,
    pub frontiers_us: u64,
    pub existing_offer_us: u64,
    pub pending_read_us: u64,
    pub die_us: u64,
    pub snooze_us: u64,
    pub reconcile_us: u64,
    pub deep_cut_us: u64,
    pub finish_him_us: u64,
    pub draw_us: u64,
    pub persist_us: u64,
    pub commit_us: u64,
    pub metadata_us: u64,
}

impl Phases {
    pub(crate) fn record(&mut self, phase: Phase, elapsed: Duration) {
        let slot = match phase {
            Phase::WriteCheckout => &mut self.write_checkout_us,
            Phase::Begin => &mut self.begin_us,
            Phase::Lock => &mut self.lock_us,
            Phase::Inputs => &mut self.inputs_us,
            Phase::Candidates => &mut self.candidates_us,
            Phase::Frontiers => &mut self.frontiers_us,
            Phase::ExistingOffer => &mut self.existing_offer_us,
            Phase::PendingRead => &mut self.pending_read_us,
            Phase::Die => &mut self.die_us,
            Phase::Snooze => &mut self.snooze_us,
            Phase::Reconcile => &mut self.reconcile_us,
            Phase::DeepCut => &mut self.deep_cut_us,
            Phase::FinishHim => &mut self.finish_him_us,
            Phase::Draw => &mut self.draw_us,
            Phase::Persist => &mut self.persist_us,
            Phase::Commit => &mut self.commit_us,
            Phase::Metadata => &mut self.metadata_us,
        };
        *slot = elapsed.as_micros() as u64;
    }

    /// Emit the one phase breakdown for this request.
    pub(crate) fn log(&self, total: Duration) {
        tracing::info!(
            operation = "roll.offer",
            total_us = total.as_micros() as u64,
            write_checkout_us = self.write_checkout_us,
            begin_us = self.begin_us,
            lock_us = self.lock_us,
            inputs_us = self.inputs_us,
            candidates_us = self.candidates_us,
            frontiers_us = self.frontiers_us,
            existing_offer_us = self.existing_offer_us,
            pending_read_us = self.pending_read_us,
            die_us = self.die_us,
            snooze_us = self.snooze_us,
            reconcile_us = self.reconcile_us,
            deep_cut_us = self.deep_cut_us,
            finish_him_us = self.finish_him_us,
            draw_us = self.draw_us,
            persist_us = self.persist_us,
            commit_us = self.commit_us,
            metadata_us = self.metadata_us,
            "roll offer phases"
        );
    }
}

/// Time one expression into the matching phase, returning its value.
macro_rules! timed {
    ($phases:ident, $phase:expr, $body:expr) => {{
        let started = Instant::now();
        let value = $body;
        $phases.record($phase, started.elapsed());
        value
    }};
}
pub(crate) use timed;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_phase_records_into_its_own_field() {
        let mut phases = Phases::default();
        phases.record(Phase::Inputs, Duration::from_millis(3));
        phases.record(Phase::Commit, Duration::from_micros(7));
        assert_eq!(phases.inputs_us, 3_000);
        assert_eq!(phases.commit_us, 7);
        assert_eq!(phases.write_checkout_us, 0);
    }
}

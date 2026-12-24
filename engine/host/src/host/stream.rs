//! The requests a shared battle's **Guest** must carry out ([`GuestStream`]), and what is left of the
//! battle for a late Guest once the Host's own game has ended it ([`GuestRest`]).

use std::collections::{BTreeMap, HashSet};

use super::Request;
use crate::wire::{Body, GuestAnswer, GuestRequest};

/// Every request made for the guest's relay, its answers, and how far it is.
#[derive(Default)]
pub(super) struct GuestStream {
    /// In order: a request's `seq` = its index + 1.
    requests: Vec<GuestRequest>,
    /// How many of them were handed out to be sent.
    handed: usize,
    /// The guest's answers by request number.
    answers: BTreeMap<u32, GuestAnswer>,
    /// Every request up to this number is answered (or no longer waited for).
    acked: u32,
    /// Requests the host decided without the guest (it was away): sent again only to be skipped.
    decided_without: HashSet<u32>,
}

impl GuestStream {
    /// Adds a request; returns its number.
    pub(super) fn push(&mut self, request: Request, mons: bool) -> u32 {
        let seq = self.requests.len() as u32 + 1;
        self.requests.push(GuestRequest { seq, request, mons, skip: false });
        seq
    }

    pub(super) fn requests(&self) -> &[GuestRequest] {
        &self.requests
    }

    pub(super) fn last_mut(&mut self) -> Option<&mut GuestRequest> {
        self.requests.last_mut()
    }

    pub(super) fn answer(&self, seq: u32) -> Option<&GuestAnswer> {
        self.answers.get(&seq)
    }

    /// The oldest request the guest hasn't answered.
    pub(super) fn unanswered(&self) -> Option<&GuestRequest> {
        self.requests.get(self.acked as usize)
    }

    /// The host chose for the guest's idle Pokémon: an answer that still comes is too late.
    pub(super) fn decide_without(&mut self, seq: u32) {
        self.decided_without.insert(seq);
    }

    pub(super) fn receive_answer(&mut self, a: GuestAnswer) {
        if !self.decided_without.contains(&a.seq) {
            self.answers.insert(a.seq, a);
        }
        self.count_acked();
    }

    /// The guest is back: everything from `next` goes out again; what it answered while its
    /// connection was down was decided without it.
    pub(super) fn resume(&mut self, next: u32, answered: u32) {
        self.acked = self.acked.max(answered);
        for s in self.acked + 1..next.saturating_sub(1) {
            if !self.answers.contains_key(&s) {
                self.decided_without.insert(s);
            }
        }
        self.count_acked();
        self.handed = (next.max(1) - 1) as usize;
    }

    fn count_acked(&mut self) {
        while self.answers.contains_key(&(self.acked + 1)) || self.decided_without.contains(&(self.acked + 1))
        {
            self.acked += 1;
        }
    }

    /// The requests not handed out yet, as pieces.
    pub(super) fn take_unsent(&mut self) -> Vec<String> {
        let unsent = self.requests.get(self.handed..).unwrap_or_default();
        let pieces = unsent
            .iter()
            .map(|q| {
                let skip = self.decided_without.contains(&q.seq);
                Body::Request(GuestRequest { skip, ..q.clone() }).to_text()
            })
            .collect();
        self.handed = self.requests.len();
        pieces
    }

    /// The guest's end is among the requests: they are all there will be.
    pub(super) fn ended(&self) -> bool {
        self.requests.last().is_some_and(|q| matches!(q.request, Request::End { .. }))
    }
}

/// A shared battle the Host's game has ended, for a Guest that hasn't: everything its relay still has
/// to carry out, up to its own end. Unlike the [`super::Host`] it needs no engine, so it can be kept while the
/// host's game goes on, into another battle too.
///
/// The guest never confirms its end, so whether it got it can't be known: a guest that didn't asks to
/// resume, and gets it again.
pub struct GuestRest {
    stream: GuestStream,
    /// What goes before the requests each time: who won, the affix view.
    first: Vec<String>,
}

impl GuestRest {
    pub(super) fn new(stream: GuestStream, first: Vec<String>) -> Self {
        GuestRest { stream, first }
    }

    /// A piece from the guest's game; gives the pieces to send it.
    pub fn receive(&mut self, body: Body) -> Vec<String> {
        match body {
            Body::Answer(a) => self.stream.receive_answer(a),
            Body::Resume { next, answered } => {
                self.stream.resume(next, answered);
                return self.first.iter().cloned().chain(self.stream.take_unsent()).collect();
            }
            _ => {} // (a pick or a Mega button: nothing is decided here any more)
        }
        Vec::new()
    }
}

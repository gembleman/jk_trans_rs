use std::cell::RefCell;

use super::{Effect, proof};
use crate::transfer::token_origins::{DocAnswer, DocQuery, ReadLog};

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    pub struct NoStore: u8 {
        const BOUNDARY_OP = 1;
        const FAIL_REASON = 1 << 1;
        const SITE_STATS = 1 << 2;
        const FORCED_DECISION = 1 << 3;
        const PRECEDING = 1 << 4;
        const WHOLE = 1 << 5;
        const EVENTS = 1 << 6;
    }
}

#[derive(Default)]
struct Frame {
    effects: Vec<Effect>,
    reads: ReadLog,
    no_store: NoStore,
}

thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

pub(super) struct FrameGuard {
    depth: usize,
}

impl FrameGuard {
    pub(super) fn open() -> Self {
        let depth = FRAMES.with_borrow_mut(|frames| {
            let depth = frames.len();
            frames.push(Frame::default());
            depth
        });
        if depth == 0 {
            proof::run_begins();
        }
        Self { depth }
    }

    pub(super) fn close(self) -> (Vec<Effect>, ReadLog, NoStore) {
        let closed = FRAMES.with_borrow_mut(|frames| {
            frames.truncate(self.depth + 1);
            let closed = frames.pop().unwrap_or_default();
            if let Some(parent) = frames.last_mut() {
                parent.effects.extend(closed.effects.iter().cloned());
                parent.no_store |= closed.no_store;
            }
            closed
        });
        (closed.effects, closed.reads, closed.no_store)
    }
}

impl Drop for FrameGuard {
    fn drop(&mut self) {
        let _ = FRAMES.try_with(|frames| {
            if let Ok(mut frames) = frames.try_borrow_mut() {
                frames.truncate(self.depth);
            }
        });
    }
}

pub(super) fn is_open() -> bool {
    FRAMES.with_borrow(|frames| !frames.is_empty())
}

pub(super) fn record(effect: Effect) {
    FRAMES.with_borrow_mut(|frames| {
        if let Some(innermost) = frames.last_mut() {
            innermost.effects.push(effect);
        }
    });
}

pub(super) fn record_read(query: DocQuery, answer: impl FnOnce() -> DocAnswer) {
    FRAMES.with_borrow_mut(|frames| {
        if let Some(innermost) = frames.last_mut() {
            innermost.reads.note(query, answer);
        }
    });
}

pub(super) fn mark_no_store(reason: NoStore) {
    let _ = FRAMES.try_with(|frames| {
        if let Ok(mut frames) = frames.try_borrow_mut() {
            for frame in frames.iter_mut() {
                frame.no_store |= reason;
            }
        }
    });
}

pub(super) fn reset() {
    let _ = FRAMES.try_with(|frames| {
        if let Ok(mut frames) = frames.try_borrow_mut() {
            frames.clear();
        }
    });
}

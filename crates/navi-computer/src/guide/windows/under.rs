//! What is under the pointer, and what has the keyboard, asked from a thread of its own at the moment of the press:
//! right after it, what was pressed may be gone.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::hands::Moment;
use super::looker::{Looker, Noticed, Shown, is_near, is_something, nameless, whose};
use crate::windows as system;

/// A pointer that stays in its place for this long may be about to press.
const RESTS: Duration = Duration::from_millis(25);
/// What was seen under the pointer is what is pressed there, if the press comes this soon.
const STAYS: Duration = Duration::from_millis(1500);
/// A page that is still coming is asked again after this.
const AGAIN: Duration = Duration::from_millis(150);
/// A program that takes longer than this to tell apart two things with the same name is only asked for it once one
/// is pressed: the next press would have to wait.
const SLOW: Duration = Duration::from_millis(120);

pub(super) struct Ask {
    /// Where the mouse was pressed. Nothing, if it was a key.
    pub place: Option<(i32, i32)>,
    pub moment: Moment,
}

pub(super) struct Answer {
    pub moment: Moment,
    pub noticed: Noticed,
}

/// One answer for each question, in their order. It ends with whoever asks.
pub(super) fn watch(asks: mpsc::Receiver<Ask>, shown: Shown) -> mpsc::Receiver<Answer> {
    let (tell, answers) = mpsc::channel();
    std::thread::spawn(move || {
        if system::start_here_freely().is_ok()
            && let Ok(looker) = Looker::new(shown)
        {
            Under { looker, known: None, pointer: None, is_slow: false }.attend(&asks, &tell);
        }
    });
    answers
}

struct Under {
    looker: Looker,
    known: Option<Noticed>,
    pointer: Option<(i32, i32)>,
    is_slow: bool,
}

impl Under {
    fn attend(mut self, asks: &mpsc::Receiver<Ask>, tell: &mpsc::Sender<Answer>) {
        loop {
            match asks.recv_timeout(RESTS) {
                Ok(Ask { place, moment }) => {
                    let noticed = self.answer(place, &moment);
                    if tell.send(Answer { moment, noticed }).is_err() {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => self.notice(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn answer(&mut self, place: Option<(i32, i32)>, moment: &Moment) -> Noticed {
        let Some((x, y)) = place else { return self.looker.focused() };
        // Seen before the press, and not long before.
        let is_it = |noticed: &Noticed| {
            is_near(noticed.place, (x, y))
                && is_something(&noticed.at)
                && noticed.since <= moment.when
                && moment.when - noticed.since < STAYS
        };
        // The press may change what is there: it is not known any more.
        if let Some(noticed) = self.known.take().filter(is_it) {
            return noticed;
        }
        // Of a menu that closed with the press, at least whose it was is known.
        if let Some(at) = whose(system::handle(moment.window)) {
            return Noticed::only((x, y), at);
        }
        if moment.stays(x, y) { self.looker.look_at(x, y) } else { Noticed::only((x, y), nameless(false)) }
    }

    /// Before the press, if there is time for it.
    fn notice(&mut self) {
        let pointer = system::pointer();
        let rests = self.pointer.zip(pointer).is_some_and(|(before, now)| is_near(before, now));
        self.pointer = pointer;
        let Some((x, y)) = pointer.filter(|_| rests) else { return };
        let lasts = |noticed: &Noticed| if is_something(&noticed.at) { STAYS / 2 } else { AGAIN };
        match &mut self.known {
            Some(noticed) if is_near(noticed.place, (x, y)) && noticed.since.elapsed() < lasts(noticed) => {
                if !noticed.is_placed && !self.is_slow {
                    let began = Instant::now();
                    let front = match system::in_front() {
                        0 => system::window_at(x, y),
                        front => front,
                    };
                    self.looker.place(noticed, front);
                    self.is_slow = began.elapsed() > SLOW;
                }
            }
            _ => self.known = Some(self.looker.look_at(x, y)),
        }
    }
}

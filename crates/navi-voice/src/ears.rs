//! The microphone, open for as long as the person wants Navi to come when it is called.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::attention::{Attention, Heard};
use crate::microphone::{MicrophoneError, listen};
use crate::name::Name;
use crate::sound;

/// Without a sound for this long, not even silence, the microphone is gone: the computer slept, or
/// somebody unplugged it. It is opened again.
const GONE: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, PartialEq)]
pub enum Ear {
    /// It listens.
    Open,
    Heard(Heard),
    /// It cannot listen, and goes on trying.
    Deaf(MicrophoneError),
}

enum Order {
    Sound(Vec<f32>),
    Failed,
    Know(Name),
    Learn(bool),
    Rest(bool),
    NeverMind,
    Enough,
    Close,
}

/// Dropped, the microphone closes.
pub struct Ears {
    orders: mpsc::Sender<Order>,
    level: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl Ears {
    pub fn open(name: Name, tell: impl Fn(Ear) + Send + 'static) -> Self {
        let (orders, inbox) = mpsc::channel();
        let level = Arc::new(AtomicU32::default());
        let (sender, loud) = (orders.clone(), level.clone());
        let thread = std::thread::spawn(move || attend(name, &inbox, &sender, &loud, tell));
        Self { orders, level, thread: Some(thread) }
    }

    /// How loud it is now, 0 to 1.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    pub fn know(&self, name: Name) {
        self.order(Order::Know(name));
    }

    /// Everything said now is the name, for it to learn.
    pub fn learn(&self, on: bool) {
        self.order(Order::Learn(on));
    }

    /// The person is speaking to Navi in another way.
    pub fn rest(&self, on: bool) {
        self.order(Order::Rest(on));
    }

    /// See [`Attention::never_mind`] and [`Attention::enough`].
    pub fn never_mind(&self) {
        self.order(Order::NeverMind);
    }

    pub fn enough(&self) {
        self.order(Order::Enough);
    }

    fn order(&self, order: Order) {
        // It fails only when it is closing.
        let _ = self.orders.send(order);
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        self.order(Order::Close);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn attend(
    mut name: Name,
    inbox: &mpsc::Receiver<Order>,
    sender: &mpsc::Sender<Order>,
    loud: &AtomicU32,
    tell: impl Fn(Ear),
) {
    let mut stream = None;
    let mut attention = Attention::new(name.clone(), sound::RATE);
    let (mut rests, mut was_told) = (false, false);
    loop {
        if stream.is_none() {
            let (sounds, failure) = (sender.clone(), sender.clone());
            // They fail only when it is closing.
            let hears = move |heard: &[f32], _: u32| drop(sounds.send(Order::Sound(heard.to_vec())));
            match listen(hears, move |_| drop(failure.send(Order::Failed))) {
                Ok((opened, rate)) => {
                    let learning = attention.learning;
                    attention = Attention::new(name.clone(), rate);
                    attention.learning = learning;
                    stream = Some(opened);
                    was_told = false;
                    tell(Ear::Open);
                }
                Err(error) if !was_told => {
                    was_told = true;
                    tell(Ear::Deaf(error));
                }
                Err(_) => {}
            }
        }
        match inbox.recv_timeout(GONE) {
            Ok(Order::Sound(_)) if rests => {}
            Ok(Order::Sound(sounds)) => {
                loud.store(sound::loudness(&sounds).to_bits(), Ordering::Relaxed);
                attention.hear(&sounds).into_iter().for_each(|heard| tell(Ear::Heard(heard)));
            }
            Ok(Order::Failed) | Err(RecvTimeoutError::Timeout) => {
                // What was being asked ends here: whoever waits for the rest of it would wait for ever.
                attention.enough().into_iter().for_each(|heard| tell(Ear::Heard(heard)));
                stream = None;
            }
            Ok(Order::Know(known)) => {
                name = known;
                attention.know(name.clone());
            }
            Ok(Order::Learn(on)) => {
                attention.learning = on;
                attention.forget();
            }
            Ok(Order::Rest(on)) => {
                rests = on;
                attention.forget();
            }
            Ok(Order::NeverMind) => attention.never_mind(),
            Ok(Order::Enough) => attention.enough().into_iter().for_each(|heard| tell(Ear::Heard(heard))),
            Ok(Order::Close) | Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

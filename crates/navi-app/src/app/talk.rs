//! One conversation: what was said, who is at work in it, and what it waits for. There may be several: the
//! one in the window, and others where work in a project goes on by itself.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use navi_core::ai::agent::Question;
use navi_core::ai::conversation::Conversation;
use navi_core::ai::team::Talks;
use navi_core::code::job::Before;
use navi_core::code::worker::Worker;
use navi_core::data::routines::Routine;
use slint::{Model, ModelRc, SharedString, VecModel};
use tokio::task::AbortHandle;

use super::App;
use crate::ui::{BlockView, Exchange, Phase, WorkState, WorkView};
use crate::view;

/// How many fit over the question.
const MOST_WORKS: usize = 4;

/// Where the program of a plan keeps the conversation, and how much of it it has.
pub(super) struct Thread {
    /// Whose it is: "claude-code".
    pub who: &'static str,
    pub id: String,
    /// How many questions it has heard.
    pub heard: usize,
}

#[derive(Default)]
pub(super) struct Talk {
    pub conversation: RefCell<Conversation>,
    pub exchanges: Rc<VecModel<Exchange>>,
    /// The answer being written, in the last exchange.
    pub answer: RefCell<Rc<VecModel<BlockView>>>,
    pub running: RefCell<Option<AbortHandle>>,
    /// Which question is the current one: news of another arrive late and are dropped.
    pub asked: Cell<u64>,
    pub phase: Cell<Phase>,
    /// What the person has to allow now.
    pub question: RefCell<Option<Question>>,
    pub thread: RefCell<Option<Thread>>,
    /// The routine whose steps are being done.
    pub following: RefCell<Option<Routine>>,
    /// The day the model was last told of.
    pub day: RefCell<String>,
    /// What the other AIs said and heard in it.
    pub others: Arc<Mutex<Talks>>,
    /// The project it is about, by its name.
    pub project: RefCell<Option<String>>,
    pub maker: RefCell<Option<Worker>>,
    pub reviewer: RefCell<Option<Worker>>,
    /// The id of the AI that does the work that goes on now, or that did the last.
    pub at_work: RefCell<String>,
    /// How the project was before that work, which has one of its own, and where that is kept.
    pub before: RefCell<Before>,
    pub store: RefCell<std::path::PathBuf>,
    /// What the person did meanwhile, for the AI to know with the next request.
    pub meanwhile: RefCell<String>,
    /// It ended while the person was elsewhere.
    pub unseen: Cell<bool>,
}

impl Talk {
    pub fn is_running(&self) -> bool {
        self.running.borrow().is_some()
    }

    /// Whatever still comes of the current question is dropped.
    pub fn abandon(&self) -> bool {
        self.asked.set(self.asked.get() + 1);
        self.question.take();
        self.running.take().inspect(AbortHandle::abort).is_some()
    }

    pub fn change_last(&self, change: impl FnOnce(&mut Exchange)) {
        if let Some(row) = self.exchanges.row_count().checked_sub(1)
            && let Some(mut exchange) = self.exchanges.row_data(row)
        {
            change(&mut exchange);
            self.exchanges.set_row_data(row, exchange);
        }
    }

    /// The question goes up, with nothing under it yet.
    pub fn show_question(&self, question: &str) {
        let answer = Rc::new(VecModel::default());
        self.exchanges.push(Exchange {
            question: question.into(),
            blocks: ModelRc::from(answer.clone()),
            waiting: true,
            ..Exchange::default()
        });
        self.answer.replace(answer);
    }

    /// Draws again an exchange that is not the last: something in it was put back.
    pub fn draw(&self, index: usize) {
        let conversation = self.conversation.borrow();
        let Some(answer) = conversation.exchanges().get(index).map(|exchange| &exchange.answer) else { return };
        let Some(shown) = self.exchanges.row_data(index) else { return };
        if let Some(blocks) = shown.blocks.as_any().downcast_ref::<VecModel<BlockView>>() {
            view::show_answer(answer, blocks);
        }
    }
}

impl App {
    /// The conversation in the window.
    pub(super) fn talk(&self) -> Rc<Talk> {
        self.here.borrow().clone()
    }

    pub(super) fn is_here(&self, talk: &Rc<Talk>) -> bool {
        Rc::ptr_eq(&self.here.borrow(), talk)
    }

    pub(super) fn set_phase(&self, talk: &Rc<Talk>, phase: Phase) {
        talk.phase.set(phase);
        if self.is_here(talk) {
            self.window.set_phase(phase);
        }
    }

    /// Puts this conversation in the window. The one that was there goes on beside it if it has work to do.
    pub(super) fn open_talk(self: &Rc<Self>, talk: &Rc<Talk>) {
        if self.is_here(talk) {
            return;
        }
        let before = self.here.replace(talk.clone());
        {
            let mut beside = self.beside.borrow_mut();
            beside.retain(|other| !Rc::ptr_eq(other, talk));
            if before.is_running() {
                beside.push(before);
            }
        }
        talk.unseen.set(false);
        self.window.set_exchanges(ModelRc::from(talk.exchanges.clone()));
        self.window.set_phase(talk.phase.get());
        self.window.set_notice(SharedString::new());
        self.show_the_conversation();
        self.show_permission();
        self.show_works();
        self.show_project();
        self.window.invoke_follow();
    }

    /// The works that go on, or ended, beside the conversation in the window.
    pub(super) fn show_works(&self) {
        let beside = self.beside.borrow();
        let mut works: Vec<WorkView> = beside
            .iter()
            .enumerate()
            .map(|(at, talk)| WorkView {
                at: at as i32,
                name: talk.project.borrow().as_deref().unwrap_or("Navi").into(),
                state: if talk.question.borrow().is_some() {
                    WorkState::Asks
                } else if talk.is_running() {
                    WorkState::Goes
                } else if talk.phase.get() == Phase::Failed {
                    WorkState::Failed
                } else {
                    WorkState::Done
                },
            })
            .collect();
        // Whoever waits for the person comes first: there may be more than fit.
        works.sort_by_key(|work| work.state != WorkState::Asks);
        self.window.set_more_works(works.len().saturating_sub(MOST_WORKS) as i32);
        works.truncate(MOST_WORKS);
        self.window.set_works(ModelRc::new(VecModel::from(works)));
    }

    /// And none of the pages that go over it.
    pub(super) fn show_the_conversation(&self) {
        self.window.set_in_history(false);
        self.window.set_in_settings(false);
        self.window.set_in_projects(false);
        self.window.set_in_guides(false);
    }

    pub(super) fn open_work(self: &Rc<Self>, index: i32) {
        let talk = usize::try_from(index).ok().and_then(|index| self.beside.borrow().get(index).cloned());
        if let Some(talk) = talk {
            self.open_talk(&talk);
        }
    }
}

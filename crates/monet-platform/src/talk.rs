//! How a file operation, which runs on a thread of its own, talks with the window: it shows how far it is, and it asks and waits.
//! With this the copy engine of Windows needs no windows of its own.

use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::HWND,
        UI::Shell::{
            IOperationsProgressDialog, IOperationsProgressDialog_Impl, IShellItem,
            PropertiesSystem::{PDOPS_CANCELLED, PDOPS_RUNNING, PDOPSTATUS},
            SIGDN_NORMALDISPLAY, SPACTION,
        },
    },
    core::{Ref, Result, implement},
};

use crate::{Wake, apps::take_string};

#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    /// These would be gone for good.
    Delete { what: String },
    /// Everything in the Recycle Bin would be.
    Empty { count: u64 },
    /// One is too large for the Recycle Bin, or its drive has none.
    NoBin { what: String },
    /// There are things with these names already. `folders`: some are folders, which would be merged.
    Conflict { names: Vec<String>, folders: bool, to: PathBuf },
    /// These did not work, with the reason. Trying again is possible for some.
    Failed { items: Vec<(String, String)>, again: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    /// Also what counts when nobody can answer.
    Cancel,
    Replace,
    Skip,
    KeepBoth,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// Between 0 and 1. `None` while Windows still counts.
    pub part: Option<f32>,
    pub bytes: (u64, u64),
    pub items: (u64, u64),
    /// What is being worked on.
    pub name: String,
}

#[derive(Default)]
struct State {
    question: Option<Question>,
    number: u64,
    answer: Option<Answer>,
    progress: Progress,
    paused: bool,
    cancelled: bool,
    finished: bool,
    /// The window is gone.
    alone: bool,
    /// For tests: this is always the answer, and what was asked is kept.
    fixed: Option<Answer>,
    asked: Vec<Question>,
    woke: Option<Instant>,
}

pub struct Talk {
    state: Mutex<State>,
    answered: Condvar,
    wake: Wake,
    pub since: Instant,
}

impl Talk {
    pub fn new(wake: Wake) -> Arc<Self> {
        Arc::new(Self { state: Mutex::default(), answered: Condvar::new(), wake, since: Instant::now() })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the user.
    pub(crate) fn ask(&self, question: Question) -> Answer {
        let mut state = self.lock();
        if let Some(fixed) = state.fixed {
            state.asked.push(question);
            return fixed;
        }
        static NUMBER: AtomicU64 = AtomicU64::new(1);
        (state.question, state.answer) = (Some(question), None);
        state.number = NUMBER.fetch_add(1, Ordering::Relaxed);
        drop(state);
        (self.wake)();
        let mut state = self.lock();
        while state.answer.is_none() && !state.alone {
            state = self.answered.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        state.question = None;
        state.answer.take().unwrap_or(Answer::Cancel)
    }

    pub fn question(&self) -> Option<Question> {
        self.lock().question.clone()
    }

    /// Every question has another one, and later ones have higher ones.
    pub fn number(&self) -> u64 {
        self.lock().number
    }

    pub fn answer(&self, answer: Answer) {
        let mut state = self.lock();
        // At once, so that it is not drawn a second time.
        state.question = None;
        state.answer = Some(answer);
        self.answered.notify_all();
    }

    /// Nobody will answer any more, so every question is a no.
    pub fn leave(&self) {
        let mut state = self.lock();
        // Nor will anybody press "Go on".
        (state.alone, state.paused) = (true, false);
        self.answered.notify_all();
    }

    pub fn finish(&self) {
        self.lock().finished = true;
    }

    pub fn is_finished(&self) -> bool {
        self.lock().finished
    }

    pub fn progress(&self) -> Progress {
        self.lock().progress.clone()
    }

    pub fn is_paused(&self) -> bool {
        self.lock().paused
    }

    pub fn pause(&self, on: bool) {
        self.lock().paused = on;
        self.answered.notify_all();
    }

    pub(crate) fn wait_while_paused(&self) {
        let mut state = self.lock();
        while state.paused {
            state = self.answered.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn cancel(&self) {
        let mut state = self.lock();
        (state.cancelled, state.paused) = (true, false);
        self.answered.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    pub(crate) fn advance(&self, bytes: (u64, u64), items: (u64, u64), what: &std::path::Path) {
        self.change(|p| {
            p.part = Some((bytes.0 as f64 / bytes.1.max(1) as f64) as f32);
            (p.bytes, p.items) = (bytes, items);
            p.name = what.file_name().unwrap_or_default().to_string_lossy().into_owned();
        });
    }

    fn change(&self, change: impl FnOnce(&mut Progress)) {
        let mut state = self.lock();
        change(&mut state.progress);
        // Windows tells this very often.
        if state.woke.is_none_or(|t| t.elapsed() > Duration::from_millis(100)) {
            state.woke = Some(Instant::now());
            drop(state);
            (self.wake)();
        }
    }

    #[cfg(test)]
    pub fn answering(answer: Answer) -> Arc<Self> {
        let talk = Self::new(Arc::new(|| ()));
        talk.lock().fixed = Some(answer);
        talk
    }

    #[cfg(test)]
    pub fn asked(&self) -> Vec<Question> {
        self.lock().asked.clone()
    }
}

/// Takes the place of the progress window of Windows.
#[implement(IOperationsProgressDialog)]
pub(crate) struct Window(pub Arc<Talk>);

impl IOperationsProgressDialog_Impl for Window_Impl {
    fn StartProgressDialog(&self, _: HWND, _: u32) -> Result<()> {
        Ok(())
    }
    fn StopProgressDialog(&self) -> Result<()> {
        Ok(())
    }
    fn SetOperation(&self, _: SPACTION) -> Result<()> {
        Ok(())
    }
    fn SetMode(&self, _: u32) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, now: u64, all: u64, bytes: u64, all_bytes: u64, items: u64, all_items: u64) -> Result<()> {
        self.0.change(|p| {
            p.part = (all > 0).then(|| (now as f64 / all as f64).clamp(0.0, 1.0) as f32);
            (p.bytes, p.items) = ((bytes, all_bytes), (items, all_items));
        });
        // Told that it is paused, Windows ends an operation with many small files half done.
        self.0.wait_while_paused();
        Ok(())
    }
    fn UpdateLocations(&self, _: Ref<IShellItem>, _: Ref<IShellItem>, item: Ref<IShellItem>) -> Result<()> {
        // SAFETY: the string is freed by `take_string`.
        let name = item.as_ref().and_then(|i| take_string(unsafe { i.GetDisplayName(SIGDN_NORMALDISPLAY) }));
        if let Some(name) = name {
            self.0.change(|p| p.name = name);
        }
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
    fn GetMilliseconds(&self, elapsed: *mut u64, remaining: *mut u64) -> Result<()> {
        // SAFETY: Windows gives places for both, or none.
        unsafe {
            if !elapsed.is_null() {
                *elapsed = self.0.since.elapsed().as_millis() as u64;
            }
            if !remaining.is_null() {
                *remaining = 0;
            }
        }
        Ok(())
    }
    fn GetOperationStatus(&self) -> Result<PDOPSTATUS> {
        Ok(if self.0.is_cancelled() { PDOPS_CANCELLED } else { PDOPS_RUNNING })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_waits_for_its_answer() {
        let talk = Talk::new(Arc::new(|| ()));
        let other = talk.clone();
        let asks = std::thread::spawn(move || {
            let first = other.ask(Question::Empty { count: 2 });
            (first, other.ask(Question::Empty { count: 3 }))
        });
        let wait = |count| {
            while talk.question() != Some(Question::Empty { count }) {
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        wait(2);
        talk.answer(Answer::Yes);
        wait(3);
        talk.leave();
        assert_eq!(asks.join().unwrap(), (Answer::Yes, Answer::Cancel), "nobody there is a no");
    }
}

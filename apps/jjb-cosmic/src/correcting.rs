// SPDX-License-Identifier: GPL-3.0-only

//! The dock's "correct spelling and grammar" button: running the local
//! model over the open note, and the strip above the dock where each
//! correction is ticked or put back. What the model may change is the
//! core's business (`jjb_core::correct`), running it `jjb_core::assist`.

use crate::app::{AppModel, Message, ScrollArea};
use crate::dockicon::DockIcon;
use crate::fl;
use crate::retro::{self, Palette};
use cosmic::iced::{Alignment, Length, Task};
use cosmic::widget;
use cosmic::{Apply, Element};
use jjb_core::assist::{self, Missing};
use jjb_core::correct::{LineEdits, Review};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

/// Purple, in a shade that reads on this paper.
pub fn purple(p: &Palette) -> cosmic::iced::Color {
    let light = p.bg.r * 0.3 + p.bg.g * 0.6 + p.bg.b * 0.1 > 0.5;
    if light {
        cosmic::iced::Color::from_rgb(0.49, 0.20, 0.84)
    } else {
        cosmic::iced::Color::from_rgb(0.72, 0.48, 1.0)
    }
}

/// Height of a row in the review list: a menu item's.
const ROW: f32 = 32.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    /// The dock button: start, or stop what is running.
    Toggle,
    /// Redraw the progress line.
    Tick,
    Done(u64, Result<Option<Vec<LineEdits>>, String>),
    Download,
    Downloaded(u64, Result<bool, String>),
    Accept(usize),
    Undo(usize),
    AcceptAll,
    UndoAll,
    /// Put the caret at a correction, scrolling it into view.
    Show(usize),
    Dismiss,
}

#[derive(Default)]
enum Job {
    #[default]
    Idle,
    /// Reading a note: its id, and (lines read, lines to read).
    Reading {
        note: String,
        progress: Arc<(AtomicUsize, AtomicUsize)>,
    },
    /// Bytes so far, of how many.
    Downloading(Arc<AtomicU64>, u64),
    /// Something to say, until dismissed.
    Notice(String),
    /// Something is missing, and how many bytes fetching it takes.
    Needs(Missing, u64),
}

#[derive(Default)]
pub struct Correcting {
    job: Job,
    /// Which run a result belongs to; a stopped run's answer is ignored.
    run: u64,
    stop: Arc<AtomicBool>,
    /// The corrections waiting in the open note, and that note's id.
    review: Option<(String, Review)>,
    /// How many there were when the list came up. The list keeps that
    /// height: were it to shrink, "Undo all" would slide under a pointer
    /// clicking its way through the undo arrows.
    listed: usize,
    /// Those of notes left before everything was decided, by note id.
    parked: HashMap<String, Review>,
}

impl Correcting {
    pub fn busy(&self) -> bool {
        matches!(self.job, Job::Reading { .. } | Job::Downloading(..))
    }

    fn halt(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.run += 1;
        self.job = Job::Idle;
    }
}

fn data_dir() -> PathBuf {
    jjb_core::platform::current().data_dir(<AppModel as cosmic::Application>::APP_ID)
}

impl AppModel {
    /// The review of the open note, if corrections are waiting in it.
    fn review(&self) -> Option<&Review> {
        let id = &self.current.as_ref()?.id;
        self.correcting
            .review
            .as_ref()
            .filter(|(note, r)| note == id && !r.is_empty())
            .map(|(_, r)| r)
    }

    /// The note's text as it goes to disk: without the corrections that
    /// have not been accepted.
    pub fn body_to_save(&mut self) -> String {
        self.follow_review();
        match self.review() {
            Some(r) => r.original(),
            None => self.blocks.body(),
        }
    }

    /// Keep the waiting corrections on their words after an edit, and the
    /// purple lines under them.
    pub fn follow_review(&mut self) {
        let Some(open) = self.current.as_ref().map(|n| n.id.clone()) else {
            return;
        };
        let Some((_, review)) = self
            .correcting
            .review
            .as_mut()
            .filter(|(note, _)| *note == open)
        else {
            return;
        };
        review.follow(&self.blocks.body());
        self.blocks.set_review(&review.places());
        if review.is_empty() {
            self.correcting.review = None;
        }
    }

    /// Leaving the open note: remember what was not decided.
    pub fn park_review(&mut self) {
        if let Some((note, review)) = self.correcting.review.take()
            && !review.is_empty()
        {
            self.correcting.parked.insert(note, review);
        }
        if matches!(self.correcting.job, Job::Notice(_)) {
            self.correcting.job = Job::Idle;
        }
    }

    /// A note was opened: bring its corrections back if its file is still
    /// what they were made for, and stop reading any other note.
    pub fn unpark_review(&mut self) {
        let Some(note) = &self.current else { return };
        let id = note.id.clone();
        if matches!(&self.correcting.job, Job::Reading { note, .. } if *note != id) {
            self.correcting.halt();
        }
        if let Some(review) = self.correcting.parked.remove(&id)
            && !note.trashed
            && review.original() == note.body
        {
            self.blocks = crate::blocks::Blocks::from_body(review.body());
            self.correcting.listed = review.fixes().len();
            self.correcting.review = Some((id, review));
            self.follow_review();
        }
    }

    pub fn correcting_update(&mut self, msg: Msg) -> Task<cosmic::Action<Message>> {
        match msg {
            Msg::Tick => {}
            Msg::Toggle if self.correcting.busy() => self.correcting.halt(),
            Msg::Toggle => return self.start_correcting(),
            Msg::Dismiss => self.correcting.job = Job::Idle,
            Msg::Download => {
                self.correcting.halt();
                let done = Arc::new(AtomicU64::new(0));
                self.correcting.job = Job::Downloading(
                    Arc::clone(&done),
                    assist::download_size(&data_dir()).max(1),
                );
                let stop = Arc::new(AtomicBool::new(false));
                self.correcting.stop = Arc::clone(&stop);
                let run = self.correcting.run;
                return job(
                    move || {
                        assist::download(
                            &data_dir(),
                            &|bytes| done.store(bytes, Ordering::Relaxed),
                            &stop,
                        )
                    },
                    move |r| Msg::Downloaded(run, r),
                );
            }
            Msg::Downloaded(run, result) if run == self.correcting.run => match result {
                Ok(true) => {
                    self.correcting.job = Job::Idle;
                    return self.start_correcting();
                }
                Ok(false) => self.correcting.job = Job::Idle,
                Err(why) => {
                    self.correcting.job =
                        Job::Notice(fl!("correct-download-failed", why = why.as_str()));
                }
            },
            Msg::Done(run, result) if run == self.correcting.run => {
                self.correcting.job = Job::Idle;
                match result {
                    Ok(Some(found)) => self.put_in(&found),
                    Ok(None) => {}
                    Err(why) => {
                        self.correcting.job =
                            Job::Notice(fl!("correct-failed", why = why.as_str()));
                    }
                }
            }
            // A run that was stopped.
            Msg::Downloaded(..) | Msg::Done(..) => {}
            Msg::Accept(i) => {
                self.decide(false, |r| r.accept(i));
            }
            Msg::AcceptAll => {
                self.decide(false, Review::accept_all);
            }
            Msg::Undo(i) => {
                self.decide(true, |r| r.undo(i));
            }
            Msg::UndoAll => {
                self.decide(true, Review::undo_all);
            }
            Msg::Show(i) => {
                let place = self.review().and_then(|r| r.places().get(i).cloned());
                if let Some((line, range)) = place {
                    self.blocks.caret_to(line, range.end);
                    return self.focus_editor();
                }
            }
        }
        Task::none()
    }

    fn start_correcting(&mut self) -> Task<cosmic::Action<Message>> {
        if self.review().is_some() {
            return Task::none();
        }
        let Some(note) = self.current.as_ref().filter(|n| !n.trashed) else {
            return Task::none();
        };
        let id = note.id.clone();
        if let Some(what) = assist::missing(&data_dir()) {
            self.correcting.job = Job::Needs(what, assist::download_size(&data_dir()));
            return Task::none();
        }
        self.correcting.halt();
        let progress = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        let stop = Arc::new(AtomicBool::new(false));
        self.correcting.stop = Arc::clone(&stop);
        self.correcting.job = Job::Reading {
            note: id,
            progress: Arc::clone(&progress),
        };
        let run = self.correcting.run;
        let body = self.blocks.body();
        job(
            move || {
                assist::review(
                    &body,
                    &data_dir(),
                    &|n, of| {
                        progress.0.store(n, Ordering::Relaxed);
                        progress.1.store(of, Ordering::Relaxed);
                    },
                    &stop,
                )
            },
            move |r| Msg::Done(run, r),
        )
    }

    /// Put the corrections into the open note, as one undo step.
    fn put_in(&mut self, found: &[LineEdits]) {
        let Some(id) = self.current.as_ref().map(|n| n.id.clone()) else {
            return;
        };
        let review = Review::apply(&self.blocks.body(), found);
        if review.is_empty() {
            self.correcting.job = Job::Notice(fl!("correct-nothing"));
            return;
        }
        self.checkpoint();
        self.blocks.replace_body(review.body());
        self.correcting.listed = review.fixes().len();
        self.correcting.review = Some((id, review));
        self.follow_review();
    }

    /// The writer decided on one or all corrections. `rewrites` is whether
    /// that changes the text on screen.
    fn decide(&mut self, rewrites: bool, how: impl FnOnce(&mut Review)) {
        if self.review().is_none() {
            return;
        }
        if rewrites {
            self.checkpoint();
        }
        if let Some((_, review)) = self.correcting.review.as_mut() {
            how(review);
            if rewrites {
                let body = review.body().to_owned();
                self.blocks.replace_body(&body);
            }
        }
        self.follow_review();
        self.touch();
    }

    /// The strip above the dock: progress, a message, or the corrections
    /// to go through.
    pub fn correcting_strip<'a>(&'a self, p: &Palette) -> Option<Element<'a, Message>> {
        // Dressed like its neighbours: the menus' typeface and row height,
        // the dock's icons, hover and outline.
        let fg = p.fg;
        let dim = p.dim;
        let msg = |m: Msg| Message::Correcting(m);
        let body = |s: String, colour: cosmic::iced::Color| {
            widget::text::body(s).class(cosmic::theme::Text::Color(colour))
        };
        let icon = |i: DockIcon| widget::svg(i.handle(fg)).width(16).height(16);
        let tip = |el: Element<'a, Message>, label: String| {
            widget::tooltip(el, retro::dim(p, label), widget::tooltip::Position::Top)
        };
        let icon_button = |i: DockIcon, m: Msg| {
            widget::button::custom(icon(i))
                .padding(6)
                .class(retro::row_class(p, false))
                .on_press(msg(m))
        };
        let button = |label: String, i: Option<DockIcon>, m: Msg| {
            let label = body(label, fg).wrapping(cosmic::iced::widget::text::Wrapping::None);
            widget::button::custom(
                widget::row::with_capacity(2)
                    .push_maybe(i.map(icon))
                    .push(label)
                    .spacing(8)
                    .align_y(Alignment::Center),
            )
            .padding([4, 8])
            .class(retro::row_class(p, false))
            .on_press(msg(m))
        };
        let line = |text: String, buttons: Vec<Element<'a, Message>>| {
            widget::row::with_capacity(3)
                .push(
                    widget::container(body(text, fg))
                        .padding([6, 6])
                        .width(Length::Fill),
                )
                .extend(buttons)
                .spacing(2)
                .align_y(Alignment::Center)
        };
        let content: Element<'a, Message> = match &self.correcting.job {
            Job::Reading { progress, .. } => {
                let (n, of) = (
                    progress.0.load(Ordering::Relaxed),
                    progress.1.load(Ordering::Relaxed),
                );
                let text = if n == 0 {
                    fl!("correct-starting")
                } else {
                    fl!("correct-reading", n = n, of = of)
                };
                line(text, vec![button(fl!("correct-stop"), None, Msg::Toggle).into()]).into()
            }
            Job::Downloading(done, size) => {
                let done = done.load(Ordering::Relaxed);
                let percent = done * 100 / size;
                line(
                    fl!("correct-downloading", percent = percent),
                    vec![button(fl!("correct-stop"), None, Msg::Toggle).into()],
                )
                .into()
            }
            Job::Needs(Missing::Model, size) => line(
                fl!(
                    "correct-needs-model",
                    name = assist::MODEL_NAME,
                    size = format!("{:.1}", *size as f64 / 1e9)
                ),
                vec![
                    button(fl!("correct-download"), None, Msg::Download).into(),
                    button(fl!("correct-dismiss"), None, Msg::Dismiss).into(),
                ],
            )
            .into(),
            Job::Needs(Missing::Engine, size) => line(
                fl!(
                    "correct-needs-engine",
                    size = size.div_ceil(1_000_000)
                ),
                vec![
                    button(fl!("correct-download"), None, Msg::Download).into(),
                    button(fl!("correct-dismiss"), None, Msg::Dismiss).into(),
                ],
            )
            .into(),
            Job::Needs(Missing::Server, _) => line(
                fl!("correct-needs-server"),
                vec![button(fl!("correct-dismiss"), None, Msg::Dismiss).into()],
            )
            .into(),
            Job::Notice(text) => line(
                text.clone(),
                vec![button(fl!("correct-dismiss"), None, Msg::Dismiss).into()],
            )
            .into(),
            Job::Idle => {
                let review = self.review()?;
                let count = review.fixes().len();
                let mut rows = widget::column::with_capacity(count);
                for (i, fix) in review.fixes().iter().enumerate() {
                    let change = widget::row::with_capacity(3)
                        .push(body(crate::links::truncate(&fix.before, 40), dim))
                        .push(body("→".to_owned(), dim))
                        .push(body(
                            crate::links::truncate(review.after(fix), 40),
                            purple(p),
                        ))
                        .spacing(8);
                    rows = rows.push(
                        widget::row::with_capacity(3)
                            .push(tip(
                                icon_button(DockIcon::Box, Msg::Accept(i)).into(),
                                fl!("correct-accept"),
                            ))
                            .push(
                                widget::button::custom(change)
                                    .padding([4, 6])
                                    .width(Length::Fill)
                                    .class(retro::row_class(p, false))
                                    .on_press(msg(Msg::Show(i))),
                            )
                            .push(tip(
                                icon_button(DockIcon::Undo, Msg::Undo(i)).into(),
                                fl!("correct-undo"),
                            ))
                            .spacing(2)
                            .height(Length::Fixed(ROW))
                            .align_y(Alignment::Center),
                    );
                }
                // More than fit: the last row in view is cut in half, and
                // the arrows make room for the scrollbar.
                let long = self.correcting.listed > 6;
                let height = ROW * if long { 5.5 } else { self.correcting.listed as f32 };
                let list: Element<'a, Message> = if long {
                    self.hover_scroll(
                        ScrollArea::Corrections,
                        cosmic::iced::widget::scrollable(rows.padding([0, 12, 0, 0]))
                            .height(Length::Fixed(height)),
                    )
                } else {
                    widget::container(rows).height(Length::Fixed(height)).into()
                };
                widget::column::with_capacity(2)
                    .push(line(
                        fl!("correct-review", n = count),
                        vec![
                            button(
                                fl!("correct-accept-all"),
                                Some(DockIcon::Todo),
                                Msg::AcceptAll,
                            )
                            .into(),
                            button(fl!("correct-undo-all"), Some(DockIcon::Undo), Msg::UndoAll)
                                .into(),
                        ],
                    ))
                    .push(list)
                    .spacing(2)
                    .into()
            }
        };
        Some(
            widget::container(content)
                .padding(6)
                // As wide as the dock below it, within reason.
                .max_width(self.dock_size.pill_width().clamp(460.0, 800.0))
                .class(retro::dock_class(p))
                .apply(widget::container)
                .width(Length::Fill)
                .align_x(Alignment::Center)
                .into(),
        )
    }

    /// Whether the dock button is lit, and whether it can be pressed.
    pub fn correcting_button(&self) -> (bool, bool) {
        let waiting = self.review().is_some();
        (self.correcting.busy() || waiting, !waiting)
    }
}

/// Run `work` off the UI thread and send what it returned.
fn job<T: Send + 'static>(
    work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
    done: impl FnOnce(Result<T, String>) -> Msg + Send + 'static,
) -> Task<cosmic::Action<Message>> {
    Task::future(async move {
        let result = tokio::task::spawn_blocking(work)
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| format!("{e:#}")));
        cosmic::Action::App(Message::Correcting(done(result)))
    })
}

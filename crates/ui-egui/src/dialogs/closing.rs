//! Coordinates document save questions with the root window's close decision.

use std::sync::Arc;

use craft::quit::{CloseAnswer, CloseGuard, CloseScope, GuardStep};
use craft::ui::dialog::{DialogHost, DialogId, StackDialog, UnsavedChangesDialog};
use craft::ui::runtime::windows::{WindowAction, WindowHost};
use deckcraft_model::Presentation;
use egui::{Context, ViewportId};
use serde_json::json;

use crate::SlideApp;
use crate::app::files::SaveOutcome;

/// Opens the guard's current document question, if one is needed: Quit asks about every unsaved presentation, Close
/// about the active one.
pub(crate) fn open(app: &mut SlideApp, ctx: &Context, host: &mut DialogHost, scope: CloseScope) -> Result<Option<DialogId>, String> {
    if scope == CloseScope::Close && app.browser_save_pending() {
        app.close_presentation();
        return Ok(None);
    }
    let uids = match scope {
        CloseScope::Close => app.session.active().filter(|doc| doc.is_dirty()).map(|doc| doc.uid).into_iter().collect(),
        _ => app.session.documents().iter().filter(|doc| doc.is_dirty()).map(|doc| doc.uid).collect(),
    };
    app.start_closing(scope, uids);
    pump(app, ctx, host);
    Ok(host.get::<UnsavedChangesDialog>().map(StackDialog::id))
}

/// Advances closing from consumed dialog answers and terminal save completions.
pub(crate) fn pump(app: &mut SlideApp, ctx: &Context, host: &mut DialogHost) {
    // Leave a displayed answer in the host while any retained write could invalidate a file.
    if app.browser_save_pending() {
        return;
    }
    let answer = host.take::<UnsavedChangesDialog>();
    let Some(mut closing) = app.dialogs.closing.take() else { return };
    if let Some(uid) = closing.deferred_close.take() {
        if !app.session.documents().iter().any(|doc| doc.uid == uid && doc.is_dirty()) {
            if let Err(reason) = close_document(app, uid) {
                app.set_status(reason);
            }
            return;
        }
        closing.guard = CloseGuard::new(CloseScope::Close, vec![uid]);
    }
    if closing.asked && closing.guard.is_finished() {
        app.dialogs.closing = Some(closing);
        return;
    }
    let mut step = if closing.pending_uid.is_some() {
        let Some(step) = completion_step(app, &mut closing) else {
            app.dialogs.closing = Some(closing);
            return;
        };
        step
    } else if closing.asked {
        let Some(answer) = answer else {
            app.dialogs.closing = Some(closing);
            return;
        };
        closing.asked = false;
        match answer.ok() {
            Some(answer) if answer.apply_to_all => closing.guard.answer_all(answer.answer),
            Some(answer) => closing.guard.answer(answer.answer),
            None => closing.guard.answer(CloseAnswer::Cancel),
        }
    } else {
        closing.guard.current().copied().map_or(GuardStep::Finished, GuardStep::Ask)
    };

    loop {
        step = match step {
            GuardStep::Save(uid) => {
                closing.pending_uid = Some(uid);
                closing.pending_snapshot = live_snapshot(app, uid);
                app.dialogs.closing = Some(closing);
                let outcome = app.save_document(uid);
                app.save_settled(uid, outcome);
                let Some(mut waiting) = app.dialogs.closing.take() else { return };
                let next = completion_step(app, &mut waiting);
                closing = waiting;
                let Some(next) = next else { break };
                next
            }
            GuardStep::Discard(uid) => {
                if closing.scope != CloseScope::Close {
                    // Recovery stays until the Quit commits: a later Cancel keeps this presentation open.
                    if let Some(doc) = live_snapshot(app, uid) {
                        closing.discarded.push(Discarded { uid, doc });
                    }
                    closing.guard.discarded()
                } else if let Err(reason) = close_document(app, uid) {
                    app.set_status(reason);
                    closing.guard.save_failed()
                } else {
                    closing.guard.discarded()
                }
            }
            GuardStep::Ask(uid) => {
                let Some(doc) = app.session.documents().iter().find(|doc| doc.uid == uid) else {
                    // An independently closed UID must never redirect the decision to another tab.
                    step = GuardStep::Discard(uid);
                    continue;
                };
                // The outstanding write may have saved a presentation that was dirty at Quit.
                if closing.scope == CloseScope::Quit && !doc.is_dirty() {
                    step = closing.guard.discarded();
                    continue;
                }
                let mut prompt = UnsavedChangesDialog::new(closing.scope, doc.title())
                    .document_wording(true)
                    .remaining(closing.guard.remaining())
                    .note(tl!("Your changes will be lost if you don't save them."));
                if let Some(reason) = closing.reason.take() {
                    prompt = prompt.reason(reason);
                }
                host.open(prompt);
                closing.asked = true;
                break;
            }
            GuardStep::Cancelled => return,
            GuardStep::Finished => {
                if closing.scope != CloseScope::Quit {
                    return;
                }
                // A presentation changed while the questions were open (a script, another window) gets its own
                // question; one still in the state it was answered for is not asked again.
                let unanswered: Vec<u64> = app
                    .session
                    .documents()
                    .iter()
                    .filter(|doc| {
                        doc.is_dirty() && !closing.discarded.iter().any(|a| a.uid == doc.uid && Arc::ptr_eq(&a.doc, &doc.doc))
                    })
                    .map(|doc| doc.uid)
                    .collect();
                if !unanswered.is_empty() {
                    closing.guard = CloseGuard::new(CloseScope::Quit, unanswered);
                    step = closing.guard.current().copied().map_or(GuardStep::Finished, GuardStep::Ask);
                    continue;
                }
                if app.session.recovery_dir.is_some() {
                    for uid in closing.discarded.iter().map(|a| a.uid) {
                        if let Err(error) = app.session.execute("file.recovery.discard", &json!({"uid": uid})) {
                            app.set_status(error.to_string());
                        }
                    }
                }
                // Retain permission after issuing Close, without issuing it again next pass.
                closing.asked = true;
                app.dialogs.closing = Some(closing);
                WindowHost::of(ctx).act(ViewportId::ROOT, WindowAction::Close);
                return;
            }
        };
    }
    app.dialogs.closing = Some(closing);
}

/// The guard and the outstanding prompt or save that may advance it.
pub(crate) struct Closing {
    guard: CloseGuard<u64>,
    scope: CloseScope,
    asked: bool,
    /// Close was requested while a write could still change this presentation's saved state.
    deferred_close: Option<u64>,
    pending_uid: Option<u64>,
    /// The document state the pending save serialized: its outcome covers that state, not a later edit.
    pending_snapshot: Option<Arc<Presentation>>,
    completion: Option<(u64, SaveOutcome)>,
    reason: Option<String>,
    /// Don't Save answers for Quit; recovery stays until Quit commits.
    discarded: Vec<Discarded>,
}

struct Discarded {
    uid: u64,
    doc: Arc<Presentation>,
}

impl SlideApp {
    /// Starts closing the named documents without entering the dialog host's lock.
    pub(crate) fn start_closing(&mut self, scope: CloseScope, uids: Vec<u64>) {
        // A live question or file ticket belongs to its guard until it settles.
        if self.dialogs.closing.as_ref().is_some_and(|closing| closing.deferred_close.is_some() || !closing.guard.is_finished()) {
            return;
        }
        self.show = None;
        self.dialogs.closing = Some(Closing {
            guard: CloseGuard::new(scope, uids),
            scope,
            asked: false,
            deferred_close: None,
            pending_uid: None,
            pending_snapshot: None,
            completion: None,
            reason: None,
            discarded: Vec::new(),
        });
    }

    pub(crate) fn defer_document_close(&mut self, uid: u64) {
        if self.dialogs.closing.is_none() {
            self.start_closing(CloseScope::Close, Vec::new());
            if let Some(closing) = self.dialogs.closing.as_mut() {
                closing.deferred_close = Some(uid);
            }
        }
    }

    /// Automation explicitly discards without a question, but cannot bypass an in-progress save.
    pub(crate) fn approve_automation_quit(&mut self) {
        if self.browser_save_pending()
            || self.dialogs.closing.as_ref().is_some_and(|c| c.deferred_close.is_some() || !c.guard.is_finished())
        {
            return;
        }
        self.start_closing(CloseScope::Quit, Vec::new());
        if let Some(closing) = self.dialogs.closing.as_mut() {
            closing.asked = true;
        }
    }

    /// Whether clean documents or a completed, uncancelled Quit guard allow the window to close.
    pub(crate) fn quit_allowed(&self) -> bool {
        !self.browser_save_pending()
            && (!self.session.documents().iter().any(|doc| doc.is_dirty())
                || self.dialogs.closing.as_ref().is_some_and(|closing| {
                    closing.scope == CloseScope::Quit && closing.guard.is_finished() && !closing.guard.is_cancelled() && closing.asked
                }))
    }
}

impl Closing {
    /// Records the matching save's terminal outcome once for the closing pump.
    pub(crate) fn settle(&mut self, uid: u64, outcome: SaveOutcome) {
        if self.pending_uid == Some(uid) && self.completion.is_none() && !matches!(outcome, SaveOutcome::Pending) {
            self.completion = Some((uid, outcome));
        }
    }
}

fn completion_step(app: &mut SlideApp, closing: &mut Closing) -> Option<GuardStep<u64>> {
    let (uid, outcome) = closing.completion.take()?;
    closing.pending_uid = None;
    let snapshot = closing.pending_snapshot.take();
    Some(match outcome {
        SaveOutcome::Saved | SaveOutcome::Downloaded => {
            let live = live_snapshot(app, uid);
            if live.as_ref().is_some_and(|live| snapshot.as_ref().is_none_or(|snapshot| !Arc::ptr_eq(live, snapshot)))
                || app.session.documents().iter().any(|doc| doc.uid == uid && doc.is_dirty())
            {
                // A later edit, or another write to the same file, still needs an answer.
                closing.guard.retry_after_failure()
            } else if closing.scope == CloseScope::Close {
                match close_document(app, uid) {
                    Ok(()) => closing.guard.saved(),
                    Err(reason) => {
                        closing.reason = Some(reason);
                        closing.guard.retry_after_failure()
                    }
                }
            } else {
                closing.guard.saved()
            }
        }
        SaveOutcome::Failed(reason) => {
            // The flow's own prompt shows this reason; a Cancel there must not open the save-failure alert for it too.
            app.dialogs.save_failures.remove(&uid);
            closing.reason = Some(reason);
            closing.guard.retry_after_failure()
        }
        SaveOutcome::Cancelled => closing.guard.save_failed(),
        SaveOutcome::Pending => return None,
    })
}

/// The document's current state, absent once it is closed.
fn live_snapshot(app: &SlideApp, uid: u64) -> Option<Arc<Presentation>> {
    app.session.documents().iter().find(|doc| doc.uid == uid).map(|doc| doc.doc.clone())
}

fn close_document(app: &mut SlideApp, uid: u64) -> Result<(), String> {
    let Some(index) = app.session.documents().iter().position(|doc| doc.uid == uid) else { return Ok(()) };
    let previous = app.session.active().map(|doc| doc.uid);
    app.session.execute("window.next", &json!({"index": index})).map_err(|error| error.to_string())?;
    let result = app.session.execute("file.close", &json!({})).map(|_| ()).map_err(|error| error.to_string());
    if let Some(index) = app.session.documents().iter().position(|doc| Some(doc.uid) == previous) {
        app.session.execute("window.next", &json!({"index": index})).map_err(|error| error.to_string())?;
    }
    result
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use craft::ui::shell::embed::CloseDecision;
    use deckcraft_engine::Session;

    use super::*;
    use crate::Services;
    use crate::test_harness::harness;

    /// Answers the open prompt through the host's programmatic answer, `None` being Cancel.
    fn answer(h: &egui_kittest::Harness<'static, SlideApp>, answer: Option<CloseAnswer>) {
        let dialogs = craft::ui::shell::WindowDialogs::of(&h.ctx, &craft::ui::runtime::env::WindowKey::main());
        dialogs.with(|host| match answer {
            Some(answer) => {
                let id = host.stack().top().expect("a prompt is open");
                host.get_dyn_mut(id).and_then(|dialog| dialog.downcast_mut::<UnsavedChangesDialog>()).expect("the prompt").set_answer(answer);
                assert!(host.confirm::<UnsavedChangesDialog>(&h.ctx));
            }
            None => assert!(host.cancel::<UnsavedChangesDialog>(&h.ctx)),
        });
    }

    #[test]
    fn a_quit_asks_for_each_unsaved_document_and_lets_the_window_close_only_after_the_last_answer() {
        let mut session = Session::new();
        for title in ["First", "Second"] {
            session.execute("file.new", &json!({})).unwrap();
            session.execute("file.properties", &json!({"title": title})).unwrap();
        }
        let uids: Vec<_> = session.documents().iter().map(|doc| doc.uid).collect();
        let mut h = harness(session, Services::default());
        h.ctx.on_begin_pass(
            "closing answer replay",
            Arc::new(|ui| {
                if ui.ctx().current_pass_index() == 0 {
                    ui.ctx().request_discard("exercise closing across both passes");
                }
            }),
        );
        h.state_mut().start_closing(CloseScope::Quit, uids.clone());
        h.run_steps(4);
        assert!(!h.state().quit_allowed());
        assert_eq!(h.state_mut().close_decision(), CloseDecision::Hold);
        answer(&h, Some(CloseAnswer::DontSave));
        h.run_steps(4);
        assert!(!h.state().quit_allowed());
        assert_eq!(h.state().dialogs.closing.as_ref().unwrap().guard.current(), uids.last());
        assert!(crate::dialogs::top_dialog(&h.ctx).is_some());
        answer(&h, None);
        h.run_steps(4);
        assert!(!h.state().quit_allowed());
        assert!(h.state().dialogs.closing.is_none());
        assert!(crate::dialogs::top_dialog(&h.ctx).is_none());
        assert_eq!(h.state().session.documents().iter().map(|doc| doc.uid).collect::<Vec<_>>(), uids);

        h.state_mut().start_closing(CloseScope::Quit, uids);
        h.run_steps(4);
        answer(&h, Some(CloseAnswer::DontSave));
        h.run_steps(4);
        assert!(!h.state().quit_allowed());
        answer(&h, Some(CloseAnswer::DontSave));
        h.run_steps(4);
        assert!(h.state().quit_allowed());
        assert!(crate::dialogs::top_dialog(&h.ctx).is_none());
        assert_eq!(h.state_mut().close_decision(), CloseDecision::Close);
    }

    fn two_unsaved() -> (Session, Vec<u64>) {
        let mut session = Session::new();
        for title in ["First", "Second"] {
            session.execute("file.new", &json!({})).unwrap();
            session.execute("file.properties", &json!({"title": title})).unwrap();
        }
        let uids = session.documents().iter().map(|doc| doc.uid).collect();
        (session, uids)
    }

    /// The bug this prevents: Don't Save for the first presentation deleted its recovery files at once, so a Cancel
    /// for the second left it open with nothing to recover after a crash.
    #[test]
    fn a_cancelled_quit_keeps_the_recovery_of_a_presentation_answered_dont_save() {
        let (mut session, uids) = two_unsaved();
        let dir = std::env::temp_dir().join(format!("deckcraft-closing-recovery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        session.recovery_dir = Some(dir.clone());
        deckcraft_engine::recovery::save(&session, &dir).unwrap();
        let recoverable = || deckcraft_engine::recovery::list(&dir).into_iter().map(|(uid, _)| uid).collect::<Vec<_>>();
        let mut h = harness(session, Services::default());
        h.state_mut().start_closing(CloseScope::Quit, uids.clone());
        h.run_steps(4);
        answer(&h, Some(CloseAnswer::DontSave));
        h.run_steps(4);
        answer(&h, None);
        h.run_steps(4);
        assert!(recoverable().contains(&uids[0]), "the Quit was cancelled, so the presentation stays recoverable");

        h.state_mut().start_closing(CloseScope::Quit, uids.clone());
        h.run_steps(4);
        answer(&h, Some(CloseAnswer::DontSave));
        h.run_steps(4);
        answer(&h, Some(CloseAnswer::DontSave));
        h.run_steps(4);
        assert!(h.state().quit_allowed());
        assert!(!uids.iter().any(|uid| recoverable().contains(uid)), "a Quit that goes through discards what was not saved");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The bug this prevents: a presentation changed by a script while Quit's question about another one was open
    /// closed with its changes, never asked about.
    #[test]
    fn a_presentation_changed_during_quit_is_asked_about() {
        let (mut session, uids) = two_unsaved();
        let second = session.documents()[1].doc.clone();
        deckcraft_engine::cmd::file::mark_saved_snapshot(&mut session, uids[1], second, None).unwrap();
        session.set_active(1);
        let mut h = harness(session, Services::default());
        h.state_mut().start_closing(CloseScope::Quit, vec![uids[0]]);
        h.run_steps(4);
        h.state_mut().session.execute("file.properties", &json!({"title": "Changed"})).unwrap();
        answer(&h, Some(CloseAnswer::DontSave));
        h.run_steps(4);
        assert!(!h.state().quit_allowed(), "the changed presentation has not been answered for");
        assert_eq!(h.state().dialogs.closing.as_ref().unwrap().guard.current(), Some(&uids[1]));
        answer(&h, Some(CloseAnswer::DontSave));
        h.run_steps(4);
        assert!(h.state().quit_allowed(), "the first answer still holds for the unchanged presentation");
    }

    fn with_delayed_browser_saves(session: Session, services: Services) -> (egui_kittest::Harness<'static, SlideApp>, Arc<craft::host::ScriptedFiles>) {
        let files = Arc::new(craft::host::ScriptedFiles::held().in_browser());
        let installed = files.clone();
        let h = crate::test_harness::harness_with(session, services, egui_kittest::Harness::builder(), move |platform| {
            platform.host = platform.host.with_files(installed)
        });
        (h, files)
    }

    #[test]
    fn a_clean_presentation_cannot_close_during_another_browser_save() {
        let mut session = Session::with_new();
        let first = session.active().unwrap().uid;
        session.execute("file.new", &json!({})).unwrap();
        let second = session.active().unwrap().uid;
        assert_ne!(first, second);
        let (mut h, files) = with_delayed_browser_saves(session, Services::default());
        assert!(matches!(h.state_mut().save_document(second), SaveOutcome::Pending));
        let ticket = h.state().pending_files.last().unwrap().ticket;
        h.state_mut().session.set_active(0);
        assert!(!h.state().session.active().unwrap().is_dirty());
        h.state_mut().close_presentation();
        h.run_steps(2);
        assert!(h.state().session.documents().iter().any(|d| d.uid == first), "a write could still replace the clean file");
        assert!(h.state_mut().run("file.close", json!({})).is_err(), "the command must not bypass the wait");
        files.answer_to(ticket, craft::host::Picked::Cancelled);
        h.run_steps(4);
        assert_eq!(h.state().session.documents().iter().map(|d| d.uid).collect::<Vec<_>>(), [second]);
    }

    #[test]
    fn undo_does_not_allow_quit_while_a_browser_save_is_pending() {
        let (mut h, files) = with_delayed_browser_saves(Session::with_new(), Services::default());
        let uid = h.state().session.active().unwrap().uid;
        h.state_mut().session.execute("slide.new", &json!({})).unwrap();
        assert!(matches!(h.state_mut().save_document(uid), SaveOutcome::Pending));
        let ticket = h.state().pending_files.last().unwrap().ticket;
        h.state_mut().session.execute("edit.undo", &json!({})).unwrap();
        assert!(!h.state().session.active().unwrap().is_dirty());
        assert_eq!(h.state_mut().close_decision(), CloseDecision::Hold);
        files.answer_to(ticket, craft::host::Picked::Saved { path: "Talk.deckcraft".into(), file_type: None });
        h.run_steps(4);
        assert!(!h.state().quit_allowed(), "the write made the presented state unsaved again");
        assert!(crate::dialogs::top_dialog(&h.ctx).is_some());
    }

    type Completions = std::rc::Rc<std::cell::RefCell<Vec<crate::CompletedBrowserSave>>>;

    fn with_retained_browser_saves(session: Session) -> (egui_kittest::Harness<'static, SlideApp>, Arc<craft::host::ScriptedFiles>, Completions) {
        let completed = Completions::default();
        let take = completed.clone();
        let services = Services { take_browser_saves: Some(Box::new(move || std::mem::take(&mut *take.borrow_mut()))), ..Default::default() };
        let (h, files) = with_delayed_browser_saves(session, services);
        (h, files, completed)
    }

    #[test]
    fn a_successful_replacement_rechecks_a_previously_clean_close() {
        use crate::CompletedBrowserSave;
        let mut session = Session::with_new();
        let first = session.active().unwrap().uid;
        session.execute("file.new", &json!({})).unwrap();
        let second = session.active().unwrap().uid;
        let (mut h, files, completed) = with_retained_browser_saves(session);
        assert!(matches!(h.state_mut().save_document(second), SaveOutcome::Pending));
        let ticket = h.state().pending_files.last().unwrap().ticket;
        h.state_mut().session.set_active(0);
        h.state_mut().close_presentation();
        files.answer_to(ticket, craft::host::Picked::Saved { path: "Talk.deckcraft".into(), file_type: None });
        completed.borrow_mut().push(CompletedBrowserSave { ticket, displaced: Some(first), suggested_name: None });
        h.run_steps(4);
        let original = h.state().session.documents().iter().find(|d| d.uid == first).unwrap();
        assert!(Arc::ptr_eq(&original.doc, &original.saved_doc));
        assert!(original.is_dirty(), "the old snapshot still exists in memory, but no longer in its file");
        assert!(crate::dialogs::top_dialog(&h.ctx).is_some(), "the close is reconsidered after displacement");
    }

    #[test]
    fn browser_save_answers_follow_write_order_not_picker_order() {
        use crate::CompletedBrowserSave;
        let mut session = Session::with_new();
        let first = session.active().unwrap().uid;
        session.execute("file.new", &json!({})).unwrap();
        let second = session.active().unwrap().uid;
        let (mut h, files, completed) = with_retained_browser_saves(session);
        assert!(matches!(h.state_mut().save_document(first), SaveOutcome::Pending));
        let saving_a_copy = h.state().pending_files.last().unwrap().ticket;
        assert!(matches!(h.state_mut().save_document(second), SaveOutcome::Pending));
        let replacing_original = h.state().pending_files.last().unwrap().ticket;
        // B writes the original file while A is still writing a new copy elsewhere. The two
        // results reach one frame; B's earlier finish must not invalidate A's later new copy.
        files.answer_to(replacing_original, craft::host::Picked::Saved { path: "Original.deckcraft".into(), file_type: None });
        files.answer_to(saving_a_copy, craft::host::Picked::Saved { path: "Copy.deckcraft".into(), file_type: None });
        completed.borrow_mut().extend([
            CompletedBrowserSave { ticket: replacing_original, displaced: Some(first), suggested_name: None },
            CompletedBrowserSave { ticket: saving_a_copy, displaced: None, suggested_name: None },
        ]);
        h.state_mut().take_file_answers();
        assert!(!h.state().blocks_browser_leave());
        assert_eq!(h.state().session.documents()[0].path.as_deref(), Some("Copy.deckcraft"));
    }

    #[test]
    fn picked_export_holds_close_and_invalidates_the_replaced_file() {
        let mut session = Session::with_new();
        let owner = session.active().unwrap().uid;
        let original = session.active().unwrap().doc.clone();
        deckcraft_engine::cmd::file::mark_saved_snapshot(&mut session, owner, original, Some("Original.pptx".into())).unwrap();
        session.execute("file.new", &json!({})).unwrap();
        let exporter = session.active().unwrap().uid;
        let (mut h, files, completed) = with_retained_browser_saves(session);
        h.state_mut().export_as("pptx", json!({}));
        let ticket = h.state().pending_files.last().unwrap().ticket;
        assert!(h.state().blocks_browser_leave(), "a picked export can displace an otherwise clean file");
        h.state_mut().session.set_active(0);
        h.state_mut().close_presentation();
        h.run_steps(2);
        assert_eq!(h.state().session.documents().len(), 2);
        files.answer_to(ticket, craft::host::Picked::Saved { path: "Original.pptx".into(), file_type: None });
        completed.borrow_mut().push(crate::CompletedBrowserSave { ticket, displaced: Some(owner), suggested_name: None });
        h.run_steps(4);
        assert!(h.state().session.documents().iter().any(|doc| doc.uid == owner && doc.is_dirty()));
        let copy_source = h.state().session.documents().iter().find(|doc| doc.uid == exporter).unwrap();
        assert!(copy_source.path.is_none(), "export must not adopt the file");
        assert!(crate::dialogs::top_dialog(&h.ctx).is_some());
    }

    #[test]
    fn mismatched_picker_suffix_records_the_actual_file_and_suggests_the_encoded_format() {
        let session = Session::with_new();
        let uid = session.active().unwrap().uid;
        let (mut h, files, completed) = with_retained_browser_saves(session);
        assert!(matches!(h.state_mut().save_document(uid), SaveOutcome::Pending));
        let ticket = h.state().pending_files.last().unwrap().ticket;
        files.answer_to(ticket, craft::host::Picked::Saved { path: "Copy.pptx".into(), file_type: None });
        completed.borrow_mut().push(crate::CompletedBrowserSave { ticket, displaced: None, suggested_name: Some("Safe.deckcraft".into()) });
        h.state_mut().take_file_answers();
        let saved = h.state().session.active().unwrap();
        assert_eq!(saved.path.as_deref(), Some("Copy.pptx"));
        assert_eq!(h.state().ui.recent.first().map(String::as_str), Some("Copy.pptx"));
        assert_eq!(crate::app::files::save_target(saved), ("Safe.deckcraft".into(), "deckcraft", None));
        assert!(!saved.is_dirty());
    }

    /// The bug this prevents: Save in the Close question on the web closed the presentation when its download
    /// finished, losing an edit made while the download was pending.
    #[test]
    fn a_download_does_not_close_a_presentation_edited_after_it_started() {
        let files = Arc::new(craft::host::ScriptedFiles::held().in_browser());
        let installed = files.clone();
        let mut h = crate::test_harness::harness_with(Session::with_new(), Services::default(), egui_kittest::Harness::builder(), move |platform| {
            platform.host = platform.host.with_files(installed)
        });
        h.state_mut().session.execute("slide.new", &json!({})).unwrap();
        let uid = h.state().session.active().unwrap().uid;
        h.state_mut().start_closing(CloseScope::Close, vec![uid]);
        h.run_steps(4);
        answer(&h, Some(CloseAnswer::Save));
        h.run_steps(4);
        let ticket = h.state().pending_files.last().expect("the download waits").ticket;
        h.state_mut().session.execute("slide.new", &json!({})).unwrap();
        files.answer_to(ticket, craft::host::Picked::Downloaded("Presentation.deckcraft".into()));
        h.run_steps(4);
        assert!(h.state().session.documents().iter().any(|doc| doc.uid == uid), "the later edit keeps the presentation open");
        assert!(crate::dialogs::top_dialog(&h.ctx).is_some(), "the later edit is asked about");
    }

    /// The `close` dialog key asks about the active presentation alone, and only when it has unsaved changes.
    #[test]
    fn the_close_key_asks_about_the_active_unsaved_presentation() {
        let mut session = Session::new();
        for title in ["First", "Second"] {
            session.execute("file.new", &json!({})).unwrap();
            session.execute("file.properties", &json!({"title": title})).unwrap();
        }
        let mut h = harness(session, Services::default());
        h.run_steps(2);
        let ctx = h.ctx.clone();
        crate::dialogs::control(h.state_mut(), &ctx, "ui.dialog.open", &json!({"id": "close"})).expect("a dialog method").unwrap();
        h.run_steps(4);
        assert!(crate::dialogs::top_dialog(&h.ctx).is_some(), "an unsaved presentation is asked about");
        answer(&h, Some(CloseAnswer::DontSave));
        h.run_steps(4);
        assert_eq!(h.state().session.documents().len(), 1, "Don't Save closes the active presentation and keeps the other");
        assert!(!h.state().quit_allowed(), "the other presentation still has its changes");

        let mut h = harness(Session::with_new(), Services::default());
        h.run_steps(2);
        let ctx = h.ctx.clone();
        crate::dialogs::control(h.state_mut(), &ctx, "ui.dialog.open", &json!({"id": "close"})).expect("a dialog method").unwrap();
        h.run_steps(4);
        assert!(crate::dialogs::top_dialog(&h.ctx).is_none(), "a presentation without changes needs no question");
    }
}

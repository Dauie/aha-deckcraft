//! In the browser, Save goes back into the document's own file and into no other.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use craft::host::{PickId, PickRequest, Picked, ScriptedFiles};
use serde_json::json;

use crate::{DOCUMENT_PURPOSE, Services, SlideApp};
use deckcraft_engine::Session;

type Harness = egui_kittest::Harness<'static, SlideApp>;

fn in_browser() -> (Harness, Arc<ScriptedFiles>) {
    let files = Arc::new(ScriptedFiles::held().in_browser());
    let installed = files.clone();
    let h = crate::test_harness::harness_with(Session::with_new(), Services::default(), egui_kittest::Harness::builder(), move |platform| {
        platform.host = platform.host.with_files(installed)
    });
    (h, files)
}

/// Changes the presentation and saves it; the browser answers with `picked`.
fn save(h: &mut Harness, files: &ScriptedFiles, picked: Picked) -> PickRequest {
    h.state_mut().session.execute("slide.new", &json!({})).unwrap();
    let _ = h.state_mut().save();
    let asked = files.requests().last().cloned().unwrap();
    assert!(files.answer_to(PickId(files.requests().len() as u64), picked));
    h.run_steps(3);
    asked
}

fn chosen(name: &str) -> Picked {
    Picked::Saved { path: name.into(), file_type: None }
}

fn dirty(h: &Harness) -> bool {
    h.state().session.active().unwrap().is_dirty()
}

#[test]
fn save_asks_once_and_then_goes_into_the_chosen_file() {
    let (mut h, files) = in_browser();
    let first = save(&mut h, &files, chosen("Plan.deckcraft"));
    assert!(first.save_as, "a new presentation has no file yet");
    assert!(first.purpose.starts_with(DOCUMENT_PURPOSE));
    assert!(!dirty(&h));
    let second = save(&mut h, &files, chosen("Plan.deckcraft"));
    assert_eq!((second.purpose, second.file_name.as_deref(), second.save_as), (first.purpose, Some("Plan.deckcraft"), false));
}

#[test]
fn a_cancelled_save_leaves_the_presentation_unsaved() {
    let (mut h, files) = in_browser();
    save(&mut h, &files, Picked::Cancelled);
    assert!(dirty(&h));
}

/// The page finds the file by the purpose, so a second presentation of the same name must not have the first one's.
#[test]
fn presentations_of_the_same_name_do_not_share_a_file() {
    let (mut h, files) = in_browser();
    let first = save(&mut h, &files, chosen("Plan.deckcraft"));
    h.state_mut().session.execute("file.new", &json!({})).unwrap();
    let other = save(&mut h, &files, chosen("Plan.deckcraft"));
    assert_ne!(first.purpose, other.purpose);
}

#[test]
fn an_exported_copy_never_goes_into_the_documents_file() {
    let (mut h, files) = in_browser();
    save(&mut h, &files, chosen("Plan.deckcraft"));
    h.state_mut().export_as("deckcraft", json!({}));
    let copy = files.requests().last().cloned().unwrap();
    assert_eq!(copy.file_name.as_deref(), Some("Plan.deckcraft"), "the same name as the document's file");
    assert!(!copy.purpose.starts_with(DOCUMENT_PURPOSE));
}

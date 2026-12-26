//! Keys that arrive together in one slow frame do what they do when each has a frame of its own.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable};
use serde_json::json;

use crate::{Services, SlideApp};
use deckcraft_engine::Session;

type Harness = egui_kittest::Harness<'static, SlideApp>;

/// A new presentation with the cursor in its empty title.
fn typing_in_the_title() -> Harness {
    let builder = egui_kittest::Harness::builder().with_size(egui::vec2(1280.0, 800.0));
    let mut h = crate::test_harness::harness_with(Session::with_new(), Services::default(), builder, |_| {});
    h.run_steps(3);
    let title = h.state().session.active().unwrap().doc.slides[0].shapes[0].id.0;
    h.state_mut().run("text.edit", json!({"id": title})).unwrap();
    h.run_steps(3);
    assert!(on_slide(&h), "the title is open for typing");
    h
}

fn on_slide(h: &Harness) -> bool {
    h.state().session.active().unwrap().selection.text.is_some()
}

fn title(h: &Harness) -> String {
    let shape = &h.state().session.active().unwrap().doc.slides[0].shapes[0];
    shape.text.as_ref().map(|t| t.paragraphs.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

fn stroke(key: Key, modifiers: Modifiers) -> Vec<Event> {
    [true, false].map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }).to_vec()
}

fn letters(text: &str) -> Vec<Event> {
    text.chars().map(|letter| Event::Text(letter.to_string())).collect()
}

/// Gives the window all of `strokes`, together in one frame or each with frames of its own.
fn give(h: &mut Harness, strokes: &[Vec<Event>], together: bool) {
    if together {
        h.input_mut().events.extend(strokes.iter().flatten().cloned());
        h.run_steps(12);
        return;
    }
    for stroke in strokes {
        h.input_mut().events.extend(stroke.iter().cloned());
        h.run_steps(6);
    }
}

#[test]
fn a_word_typed_right_after_ctrl_f_goes_into_the_search() {
    for together in [false, true] {
        let mut h = typing_in_the_title();
        give(&mut h, &[letters("Plan"), stroke(Key::F, Modifiers::COMMAND), letters("needle")], together);
        let find = h.get_by_role_and_label(Role::TextInput, "Find what:");
        assert_eq!(find.value().as_deref(), Some("needle"), "together: {together}");
        assert_eq!(title(&h), "Plan", "together: {together}");
    }
}

/// Escape ends typing. What letters do then depends on the selection, not on how fast they come.
#[test]
fn letters_right_after_escape_do_what_they_do_after_a_pause() {
    let [paused, at_once] = [false, true].map(|together| {
        let mut h = typing_in_the_title();
        give(&mut h, &[letters("abc"), stroke(Key::Escape, Modifiers::NONE), letters("def")], together);
        (title(&h), on_slide(&h))
    });
    assert_ne!(paused.0, "abcdef", "Escape ends typing");
    assert_eq!(at_once, paused);
}

#[test]
fn lines_typed_at_once_keep_every_letter() {
    let mut h = typing_in_the_title();
    let enter = || stroke(Key::Enter, Modifiers::NONE);
    give(&mut h, &[letters("one"), enter(), letters("two"), enter(), letters("three")], true);
    assert_eq!(title(&h), "one\ntwo\nthree");
}

//! Keys that arrive together in one slow frame do what they do when each has a frame of its own.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable};
use serde_json::json;

use crate::{Services, test_harness::Framed};
use deckcraft_engine::Session;

type Harness = egui_kittest::Harness<'static, Framed>;

/// A new presentation with the cursor in its empty title.
fn typing_in_the_title() -> Harness {
    let builder = egui_kittest::Harness::builder().with_size(egui::vec2(1280.0, 800.0));
    let mut h = crate::test_harness::harness_framed(Session::with_new(), Services::default(), builder, |app, ui| {
        app.logic(ui.ctx());
        app.ui(ui);
    });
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

#[test]
fn end_return_and_tab_reach_the_title_and_focused_canvas() {
    use craft::keymap::{Chord, Key as CraftKey, Mods};
    use craft::ui::runtime::{focus, keys};

    let builder = egui_kittest::Harness::builder().with_size(egui::vec2(1280.0, 800.0));
    let mut h = crate::test_harness::harness_framed(Session::with_new(), Services::default(), builder, |app, ui| {
        app.logic(ui.ctx());
        app.ui(ui);
    });
    h.run_steps(3);
    let st = h.state().session.active().unwrap();
    let shape = &st.doc.slides[0].shapes[0];
    let title_id = shape.id;
    let x = deckcraft_engine::cmd::xfrm_of(&st.doc, &st.selection, shape);
    let title_at = h.state().canvas_view.to_screen(deckcraft_geom::Point::new(x.x + x.w / 2.0, x.y + 30.0));
    h.hover_at(title_at);
    h.run_steps(2);
    for pressed in [true, false] {
        let time = h.ctx.input(|i| i.time) + 0.05;
        h.input_mut().time = Some(time);
        h.input_mut().events.push(Event::PointerButton { pos: title_at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.run_steps(1);
    }
    h.run_steps(3);
    let editing = h.state().session.active().unwrap().selection.text.as_ref();
    assert_eq!(editing.map(|text| text.shape), Some(title_id), "a pointer click opens the empty title for typing");
    give(&mut h, &[letters("abcdef")], false);
    let id = h.state().session.active().unwrap().selection.text.as_ref().unwrap().shape.0;
    h.state_mut().run("text.edit", json!({"id": id, "at": [0, 1]})).unwrap();
    h.run_steps(3);
    let st = h.state().session.active().unwrap();
    let selection = st.selection.text.as_ref().unwrap();
    let (top, bottom) = deckcraft_engine::cmd::text::caret_line(st, selection).expect("title caret");
    let at = h.state().canvas_view.to_screen(deckcraft_geom::Point::new(top.x, (top.y + bottom.y) / 2.0));
    let mut events = vec![Event::PointerMoved(at)];
    events.extend([true, false].map(|pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }));
    events.extend(stroke(Key::End, Modifiers::NONE));
    h.input_mut().events.extend(events);
    h.run_steps(1);
    assert_eq!(h.state().keys_after_hook, [Key::End], "the app hook leaves End in the clicked frame");
    // Craft's pointer handling defers the tail after the press to this pass.
    h.run_steps(1);
    assert_eq!(h.state().session.active().unwrap().selection.text.as_ref().unwrap().caret, (0, 6));

    h.input_mut().events.extend(stroke(Key::Enter, Modifiers::NONE));
    h.run_steps(1);
    assert_eq!(h.state().keys_after_hook, [Key::Enter]);
    assert_eq!(title(&h), "abcdef\n", "one Return adds one paragraph immediately");
    h.input_mut().events.extend(stroke(Key::Escape, Modifiers::NONE));
    h.run_steps(1);
    assert!(!on_slide(&h));

    // Without canvas focus, Tab navigates the window; only send it once the slide has the keyboard.
    let tab = Chord::new(Mods::NONE, CraftKey::Tab);
    let mut trace = Vec::new();
    let mut canvas_focused = false;
    for frame in 0..=10 {
        let stop = focus::focused_rec(&h.ctx).map(|rec| rec.stop);
        canvas_focused = stop.as_ref().is_some_and(|stop| stop.keys.chrome_key && !stop.text);
        let focused = stop.map(|stop| (stop.id, stop.root, stop.keys.chrome_key, stop.text));
        let has_any = focus::has_any(&h.ctx);
        let focus_holds_tab = keys::focus_holds(&h.ctx, &tab);
        trace.push(format!("frame {frame}: stop (id, root, chrome_key, text)={focused:?}, has_any={has_any}, focus_holds_tab={focus_holds_tab}"));
        if canvas_focused || frame == 10 {
            break;
        }
        h.run_steps(1);
    }
    let trace = trace.join("\n");
    assert!(canvas_focused, "the canvas did not get keyboard focus after Escape:\n{trace}");

    let before = h.state().session.active().unwrap().selection.shapes.clone();
    h.input_mut().events.extend(stroke(Key::Tab, Modifiers::NONE));
    h.run_steps(1);
    assert_eq!(h.state().keys_after_hook, [Key::Tab], "Tab must reach the app hook:\n{trace}");
    h.run_steps(1);
    let after = h.state().session.active().unwrap().selection.shapes.clone();
    assert_eq!(after.len(), 1, "standalone Tab selects exactly one shape:\n{trace}");
    assert_ne!(after, before, "standalone Tab moves the slide selection by the next frame:\n{trace}");
    for _ in 0..2 {
        h.run_steps(1);
        assert_eq!(h.state().session.active().unwrap().selection.shapes, after, "one Tab does not move selection again:\n{trace}");
    }
}

//! What closing something frees: a tab, a result, a dialog or the window that stays alive
//! is memory the app never gets back.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gpui::{Context, Global, IntoElement, Render, TestAppContext, Window, div};

use super::*;

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

struct Freed(Arc<AtomicBool>);

impl Global for Freed {}

impl Drop for Freed {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[gpui::test]
fn the_app_of_a_test_with_a_window_is_freed_at_its_end(cx: &mut TestAppContext) {
    let freed = Arc::new(AtomicBool::new(false));
    let mut other = cx.new_app();
    other.update(|cx| cx.set_global(Freed(freed.clone())));
    release_app_at_end(&other);
    other.add_window_view(|_, _| Blank);
    drop(other);
    assert!(!freed.load(Ordering::SeqCst), "the window keeps the app");

    // @NOTE: what the test macro does last.
    cx.dispatcher.drain_tasks();

    assert!(freed.load(Ordering::SeqCst));
}

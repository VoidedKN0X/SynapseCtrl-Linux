// SPDX-License-Identifier: GPL-3.0-only
//! The Ctrl easter egg (EasterEgg.kt): open @neo's account and the screen briefly turns into the
//! Matrix, falling green code with a short line of text. It plays for a moment, goes away by itself
//! and never changes anything.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::ui::window::Window;

const GLYPHS: [&str; 18] = ["0", "1", "7", "Z", "=", "+", ":", "*", "<", ">", "Ж", "Ψ", "λ", "Σ", "ж", "ψ", "3", "9"];

/// Plays falling green code with `text` in a bubble at the top.
pub fn matrix(text: &str) {
    let Some(win) = Window::current() else { return };
    let layer = gtk::Overlay::new();
    layer.set_can_target(false);
    let area = gtk::DrawingArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    let start = glib::monotonic_time();
    // Each column: x as a share of the width, speed, and a seed for its glyphs.
    let cols: Rc<Vec<(f64, f64, usize)>> = Rc::new((0..28).map(|i| (((i * 37) % 100) as f64 / 100.0, 0.6 + ((i * 53) % 12) as f64 / 10.0, i * 7)).collect());
    let c2 = cols.clone();
    area.set_draw_func(move |_, cr, w, h| {
        let s = (glib::monotonic_time() - start) as f64 / 1_000_000.0;
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.8);
        let _ = cr.paint();
        cr.select_font_face("monospace", gtk::cairo::FontSlant::Normal, gtk::cairo::FontWeight::Normal);
        cr.set_font_size(14.0);
        for (x, speed, seed) in c2.iter() {
            let top = (-0.4 + s * speed * 0.45) * h as f64;
            for k in 0..14 {
                let y = top + k as f64 * 16.0;
                let alpha = 0.35 + 0.65 * (k as f64 / 13.0);
                cr.set_source_rgba(0.235, 1.0, 0.478, alpha);
                cr.move_to(x * w as f64, y);
                let _ = cr.show_text(GLYPHS[(seed + k + (s * 8.0) as usize) % GLYPHS.len()]);
            }
        }
    });
    layer.set_child(Some(&area));
    let bubble = gtk::Label::builder().label(text).css_classes(["egg"]).halign(gtk::Align::Center).valign(gtk::Align::Start).margin_top(60).build();
    layer.add_overlay(&bubble);
    win.overlay().add_overlay(&layer);
    glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
        let s = (glib::monotonic_time() - start) as f64 / 1_000_000.0;
        area.queue_draw();
        layer.set_opacity(if s > 2.8 { (3.4 - s).max(0.0) / 0.6 } else { 1.0 });
        if s > 3.4 {
            if let Some(o) = layer.parent().and_downcast::<gtk::Overlay>() {
                o.remove_overlay(&layer);
            }
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

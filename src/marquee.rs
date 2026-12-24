//! Rubber-band selection: press on empty space in the file view and drag to
//! select every item the rectangle touches. Holding the pointer near or past
//! the top or bottom edge scrolls the view, and the rectangle stays anchored
//! to the content where the drag began.
use super::*;
use knave_ui::{Border, CornerRadii, DisplayCommand, Rect, ShapePaint, Transform2D};
use std::time::Duration;

/// Movement in logical pixels before a press on empty space becomes a drag.
const THRESHOLD: f32 = 4.0;
/// The scroll bar strip at the right edge of the view stays with the scroll view.
const SCROLLBAR: f32 = 14.0;
/// Distance from the top or bottom edge where auto-scroll starts.
const EDGE: f32 = 36.0;
/// Fastest auto-scroll step, reached this far into or past the edge.
const MAX_STEP: f32 = 30.0;
const RAMP: f32 = 120.0;
const TICK: Duration = Duration::from_millis(16);

pub struct Marquee {
    /// Press point; `y` is relative to the top of the scrolled content.
    start: [f32; 2],
    now: [f32; 2],
    /// Selection kept underneath the rectangle (Ctrl or Shift held at press).
    base: BTreeSet<usize>,
    active: bool,
    /// Keeps the auto-scroll ticker alive while the pointer is at an edge.
    ticker: Option<Arc<AtomicBool>>,
    /// The wheel scrolled the view; reselect after the next layout.
    scrolled: bool,
}
impl Marquee {
    fn rect(&self, top: f32) -> Rect {
        let [x0, y0] = [self.start[0], self.start[1] + top];
        let [x1, y1] = self.now;
        Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs())
    }
}
impl Drop for Marquee {
    fn drop(&mut self) {
        if let Some(t) = &self.ticker {
            t.store(false, Ordering::Relaxed)
        }
    }
}
fn inside(r: Rect, p: [f32; 2]) -> bool {
    p[0] >= r.x && p[0] < r.x + r.width && p[1] >= r.y && p[1] < r.y + r.height
}
/// Scroll step for a pointer at `y` in a view: negative scrolls up.
fn edge_step(view: Rect, y: f32) -> f32 {
    let ramp = |depth: f32| (depth / RAMP).clamp(0.1, 1.0) * MAX_STEP;
    if y < view.y + EDGE {
        -ramp(view.y + EDGE - y)
    } else if y > view.y + view.height - EDGE {
        ramp(y - (view.y + view.height - EDGE))
    } else {
        0.0
    }
}
impl Files {
    /// Visible item indices on the current page.
    fn page_range(&self) -> std::ops::Range<usize> {
        let start = (self.page * PAGE).min(self.items.len());
        start..(start + PAGE).min(self.items.len())
    }
    /// Top of the scrolled content, which moves up as the view scrolls down.
    fn content_top(&self) -> f32 {
        self.scene.bounds(ElementId(9)).map_or(0.0, |r| r.y)
    }
    /// Select what the rectangle touches, keeping the base selection.
    fn marquee_select(&mut self, ctx: &mut AppContext) -> AppResult {
        if self.picker.as_ref().is_some_and(|p| !p.multiple) {
            return Ok(());
        }
        let top = self.content_top();
        let Some(m) = &self.marquee else {
            return Ok(());
        };
        let rect = m.rect(top);
        let mut selected: BTreeSet<usize> = m
            .base
            .iter()
            .copied()
            .filter(|&i| self.picker_matches(i))
            .collect();
        for i in self.page_range() {
            if self.picker_matches(i)
                && self
                    .scene
                    .bounds(ElementId(1000 + i as u64))
                    .is_some_and(|r| r.intersection(rect).is_some())
            {
                selected.insert(i);
            }
        }
        if selected != self.selected {
            let previous = std::mem::replace(&mut self.selected, selected);
            self.cursor = self.selected.last().copied();
            self.anchor = self.selected.first().copied();
            self.update_selection(previous, ctx)?;
        }
        ctx.request_redraw();
        Ok(())
    }
    /// Start or stop the ticker that drives auto-scroll at the view's edges.
    fn marquee_ticker(&mut self, ctx: &AppContext) {
        let view = self.scene.bounds(ElementId(80));
        let Some(m) = &mut self.marquee else { return };
        let at_edge = m.active && view.is_some_and(|v| edge_step(v, m.now[1]) != 0.0);
        if at_edge == m.ticker.is_some() {
            return;
        }
        if let Some(t) = m.ticker.take() {
            t.store(false, Ordering::Relaxed);
            return;
        }
        let Some(wake) = ctx.wake_handle() else {
            return;
        };
        let running = Arc::new(AtomicBool::new(true));
        m.ticker = Some(running.clone());
        std::thread::spawn(move || {
            while running.load(Ordering::Relaxed) {
                std::thread::sleep(TICK);
                if !running.load(Ordering::Relaxed) || !wake.wake() {
                    break;
                }
            }
        });
    }
    /// One auto-scroll step, run from `wake` while the ticker is alive.
    pub fn marquee_tick(&mut self, text: &mut dyn TextMeasurer, ctx: &mut AppContext) -> AppResult {
        let Some(view) = self.scene.bounds(ElementId(80)) else {
            return Ok(());
        };
        let Some(m) = &mut self.marquee else {
            return Ok(());
        };
        if std::mem::take(&mut m.scrolled) {
            self.scene.layout(ctx.inner_size(), text);
            self.marquee_select(ctx)?;
        }
        let Some(m) = self.marquee.as_ref().filter(|m| m.ticker.is_some()) else {
            return Ok(());
        };
        let step = edge_step(view, m.now[1]);
        if step == 0.0 {
            return Ok(());
        }
        let top = self.content_top();
        self.scene.event(Input::Scroll {
            position: [view.x + view.width / 2.0, view.y + view.height / 2.0],
            delta: [0.0, step],
        });
        self.scene.layout(ctx.inner_size(), text);
        if self.content_top() != top {
            self.marquee_select(ctx)?;
        }
        Ok(())
    }
    pub fn marquee_pointer(&mut self, input: &Input, ctx: &mut AppContext) -> AppResult<bool> {
        match *input {
            Input::PointerDown(p) => {
                if self.mode != 0
                    || self.preview.is_some()
                    || self.properties.is_some()
                    || self.scene.capture().is_some()
                    || self.in_rename_field(p)
                {
                    return Ok(false);
                }
                let Some(view) = self.scene.bounds(ElementId(80)) else {
                    return Ok(false);
                };
                let content = Rect::new(
                    view.x,
                    view.y,
                    (view.width - SCROLLBAR).max(0.0),
                    view.height,
                );
                if !inside(content, p)
                    || self.page_range().any(|i| {
                        self.scene
                            .bounds(ElementId(1000 + i as u64))
                            .is_some_and(|r| inside(r, p))
                    })
                {
                    return Ok(false);
                }
                let keep = self.modifiers.control || self.modifiers.shift;
                self.marquee = Some(Marquee {
                    start: [p[0], p[1] - self.content_top()],
                    now: p,
                    base: if keep {
                        self.selected.clone()
                    } else {
                        BTreeSet::new()
                    },
                    active: false,
                    ticker: None,
                    scrolled: false,
                });
                // The press belongs to the selection, not the scene: close menus and
                // leave text fields, but don't let the scene capture the pointer (which
                // would block scrolling) or focus a control (which would turn arrow keys
                // into focus movement instead of selection).
                self.scene.event(Input::Cancel);
                self.scene.set_focus(None)?;
                Ok(true)
            }
            Input::PointerMove(p) => {
                let top = self.content_top();
                let Some(m) = &mut self.marquee else {
                    return Ok(false);
                };
                m.now = p;
                let start = [m.start[0], m.start[1] + top];
                if !m.active && (p[0] - start[0]).abs().max((p[1] - start[1]).abs()) < THRESHOLD {
                    return Ok(true);
                }
                m.active = true;
                self.marquee_select(ctx)?;
                self.marquee_ticker(ctx);
                Ok(true)
            }
            Input::PointerUp(_) => {
                let Some(m) = self.marquee.take() else {
                    return Ok(false);
                };
                // A plain click on empty space clears the selection.
                if !m.active && m.base.is_empty() && !self.selected.is_empty() {
                    let previous = std::mem::take(&mut self.selected);
                    self.cursor = None;
                    self.anchor = None;
                    self.update_selection(previous, ctx)?;
                }
                ctx.request_redraw();
                Ok(true)
            }
            Input::Scroll { .. } => {
                let Some(m) = self.marquee.as_mut().filter(|m| m.active) else {
                    return Ok(false);
                };
                // Scroll now; the selection follows once the view is laid out again.
                m.scrolled = true;
                self.scene.event(input.clone());
                if let Some(wake) = ctx.wake_handle() {
                    wake.wake();
                }
                ctx.request_redraw();
                Ok(true)
            }
            _ => Ok(false),
        }
    }
    pub fn marquee_overlay(&self) -> Vec<DisplayCommand> {
        let Some(m) = self.marquee.as_ref().filter(|m| m.active) else {
            return Vec::new();
        };
        let accent = |a| knave_ui::Color::rgba(96, 203, 237, a);
        vec![DisplayCommand::Shape {
            bounds: m.rect(self.content_top()),
            paint: ShapePaint {
                fill: Some(accent(46)),
                border: Some(Border {
                    color: accent(210),
                    width: 1.0,
                }),
                radii: CornerRadii::uniform(3.0),
                ..ShapePaint::fill(accent(46))
            },
            transform: Transform2D::IDENTITY,
            clip: self.scene.bounds(ElementId(80)),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Metrics;
    impl TextMeasurer for Metrics {
        fn measure(&mut self, text: &str, style: &knave_ui::TextStyle, width: f32) -> TextLayout {
            TextLayout {
                size: [
                    (text.chars().count() as f32 * 8.0).min(width),
                    style.line_height,
                ],
                carets: vec![],
            }
        }
        fn measure_spans(
            &mut self,
            spans: &[knave_ui::TextSpan],
            style: &knave_ui::TextStyle,
            width: f32,
        ) -> TextLayout {
            let text: String = spans.iter().map(|s| s.text.as_str()).collect();
            self.measure(&text, style, width)
        }
    }
    /// Mirrors the window host: the app sees pointer input first, then the scene.
    fn host(app: &mut Files, ctx: &mut AppContext, input: Input) {
        app.scene.layout(ctx.inner_size(), &mut Metrics);
        if !app.marquee_pointer(&input, ctx).unwrap() {
            app.scene.event(input);
        }
        app.scene.layout(ctx.inner_size(), &mut Metrics);
    }
    fn key(app: &mut Files, ctx: &mut AppContext, key: Key, shift: bool) {
        let modifiers = KeyModifiers {
            shift,
            ..Default::default()
        };
        let handled = app
            .scene
            .event(Input::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
            })
            .handled;
        assert!(!handled, "the scene must leave {key:?} to the selection");
        if !handled {
            app.key_event(&knave_app::KeyEvent::new(key, true, false, modifiers), ctx)
                .unwrap();
        }
    }
    #[test]
    fn drag_selection_works_with_shift_arrows_auto_scroll_and_the_wheel() {
        let tmp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        for i in 0..200 {
            fs::write(tmp.path().join(format!("f{i:03}")), b"x").unwrap();
        }
        let mut app = new_files(tmp.path().canonicalize().unwrap(), None).unwrap();
        let mut ctx = AppContext::headless([1000.0, 670.0], 1.0);
        app.render(&mut ctx).unwrap();
        app.scene.layout(ctx.inner_size(), &mut Metrics);
        let first = app.scene.bounds(ElementId(1000)).unwrap();
        let second = app.scene.bounds(ElementId(1001)).unwrap();
        let view = app.scene.bounds(ElementId(80)).unwrap();
        let start = [first.x - 2.0, first.y - 2.0];
        host(&mut app, &mut ctx, Input::PointerDown(start));
        host(
            &mut app,
            &mut ctx,
            Input::PointerMove([second.x + 5.0, second.y + 5.0]),
        );
        host(
            &mut app,
            &mut ctx,
            Input::PointerUp([second.x + 5.0, second.y + 5.0]),
        );
        assert_eq!(app.selected, BTreeSet::from([0, 1]));
        // Shift+arrows extend the dragged selection from where it ended.
        key(&mut app, &mut ctx, Key::Right, true);
        assert_eq!(app.selected, BTreeSet::from([0, 1, 2]));
        key(&mut app, &mut ctx, Key::Down, true);
        assert!(app.selected.len() > 3);
        // Holding at the bottom edge scrolls even though the press began in the view.
        host(&mut app, &mut ctx, Input::PointerDown(start));
        host(
            &mut app,
            &mut ctx,
            Input::PointerMove([first.x + 10.0, view.y + view.height + 30.0]),
        );
        let top = app.content_top();
        app.marquee.as_mut().unwrap().ticker = Some(Arc::new(AtomicBool::new(true)));
        for _ in 0..10 {
            app.marquee_tick(&mut Metrics, &mut ctx).unwrap();
        }
        assert!(app.content_top() < top, "auto-scroll moved the view");
        app.marquee.as_mut().unwrap().ticker = None;
        // The wheel also scrolls mid-drag, and the selection follows on the next wake.
        let before = app.selected.len();
        let top = app.content_top();
        host(
            &mut app,
            &mut ctx,
            Input::Scroll {
                position: [first.x + 10.0, view.y + 50.0],
                delta: [0.0, 300.0],
            },
        );
        app.marquee_tick(&mut Metrics, &mut ctx).unwrap();
        assert!(
            app.content_top() < top,
            "the wheel scrolled during the drag"
        );
        assert!(
            app.selected.len() > before,
            "{} > {before}",
            app.selected.len()
        );
    }
    #[test]
    fn holding_the_drag_at_the_bottom_edge_scrolls_and_extends_the_selection() {
        let tmp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        for i in 0..200 {
            fs::write(tmp.path().join(format!("f{i:03}")), b"x").unwrap();
        }
        let mut app = new_files(tmp.path().canonicalize().unwrap(), None).unwrap();
        let size = [1000.0, 670.0];
        let mut ctx = AppContext::headless(size, 1.0);
        app.render(&mut ctx).unwrap();
        app.scene.layout(size, &mut Metrics);
        let first = app.scene.bounds(ElementId(1000)).unwrap();
        let view = app.scene.bounds(ElementId(80)).unwrap();
        let start = [first.x - 2.0, first.y - 2.0];
        app.marquee_pointer(&Input::PointerDown(start), &mut ctx)
            .unwrap();
        let bottom = [first.x + 10.0, view.y + view.height + 40.0];
        app.marquee_pointer(&Input::PointerMove(bottom), &mut ctx)
            .unwrap();
        let before = app.selected.len();
        let top = app.content_top();
        // Headless contexts have no wake handle, so drive the ticker by hand.
        app.marquee.as_mut().unwrap().ticker = Some(Arc::new(AtomicBool::new(true)));
        for _ in 0..20 {
            app.marquee_tick(&mut Metrics, &mut ctx).unwrap();
        }
        assert!(app.content_top() < top, "the view scrolled down");
        assert!(
            app.selected.len() > before,
            "{} > {before}",
            app.selected.len()
        );
        // The rectangle still starts at the first item, now above the view.
        assert!(app.selected.contains(&0));
        assert!(!app.marquee_overlay().is_empty());
    }
    #[test]
    fn dragging_over_empty_space_selects_touched_items_and_a_click_clears() {
        let tmp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        for i in 0..30 {
            fs::write(tmp.path().join(format!("f{i:02}")), b"x").unwrap();
        }
        let mut app = new_files(tmp.path().canonicalize().unwrap(), None).unwrap();
        let size = [1000.0, 670.0];
        let mut ctx = AppContext::headless(size, 1.0);
        app.render(&mut ctx).unwrap();
        app.scene.layout(size, &mut Metrics);
        let first = app.scene.bounds(ElementId(1000)).unwrap();
        let second = app.scene.bounds(ElementId(1001)).unwrap();
        // Start in the gap left of the first item and sweep across the first two.
        let start = [first.x - 2.0, first.y - 2.0];
        let mut send = |app: &mut Files, input| app.marquee_pointer(&input, &mut ctx).unwrap();
        assert!(send(&mut app, Input::PointerDown(start)));
        assert!(send(
            &mut app,
            Input::PointerMove([second.x + 10.0, second.y + 10.0])
        ));
        assert_eq!(app.selected, BTreeSet::from([0, 1]));
        assert!(!app.marquee_overlay().is_empty());
        send(
            &mut app,
            Input::PointerUp([second.x + 10.0, second.y + 10.0]),
        );
        assert!(app.marquee.is_none());
        // A click without movement on empty space clears the selection.
        send(&mut app, Input::PointerDown(start));
        send(&mut app, Input::PointerUp(start));
        assert!(app.selected.is_empty());
        // Pressing on an item leaves it to the scene (drag and drop, activation).
        let on_item = [first.x + 10.0, first.y + 10.0];
        assert!(!send(&mut app, Input::PointerDown(on_item)));
        assert!(app.marquee.is_none());
    }
    #[test]
    fn rectangle_is_normalized_whichever_way_it_is_dragged() {
        let m = Marquee {
            start: [50.0, 40.0],
            now: [10.0, 90.0],
            base: BTreeSet::new(),
            active: true,
            ticker: None,
            scrolled: false,
        };
        assert_eq!(m.rect(0.0), Rect::new(10.0, 40.0, 40.0, 50.0));
        // Scrolling the content up by 30 moves the anchored start with it.
        assert_eq!(m.rect(-30.0), Rect::new(10.0, 10.0, 40.0, 80.0));
    }
}

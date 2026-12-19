//! Rubber-band selection: press on empty space in the file view and drag to
//! select every item the rectangle touches.
use super::*;
use knave_ui::{Border, CornerRadii, DisplayCommand, Rect, ShapePaint, Transform2D};

/// Movement in logical pixels before a press on empty space becomes a drag.
const THRESHOLD: f32 = 4.0;
/// The scroll bar strip at the right edge of the view stays with the scroll view.
const SCROLLBAR: f32 = 14.0;

pub struct Marquee {
    start: [f32; 2],
    now: [f32; 2],
    /// Selection kept underneath the rectangle (Ctrl or Shift held at press).
    base: BTreeSet<usize>,
    active: bool,
}
impl Marquee {
    fn rect(&self) -> Rect {
        let [x0, y0] = self.start;
        let [x1, y1] = self.now;
        Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs())
    }
}
fn inside(r: Rect, p: [f32; 2]) -> bool {
    p[0] >= r.x && p[0] < r.x + r.width && p[1] >= r.y && p[1] < r.y + r.height
}
impl Files {
    /// Visible item indices on the current page.
    fn page_range(&self) -> std::ops::Range<usize> {
        let start = (self.page * PAGE).min(self.items.len());
        start..(start + PAGE).min(self.items.len())
    }
    pub fn marquee_pointer(&mut self, input: &Input, ctx: &mut AppContext) -> AppResult<bool> {
        match *input {
            Input::PointerDown(p) => {
                if self.mode != 0 || self.preview.is_some() || self.scene.capture().is_some() {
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
                    start: p,
                    now: p,
                    base: if keep {
                        self.selected.clone()
                    } else {
                        BTreeSet::new()
                    },
                    active: false,
                });
                // The scene still sees the press, so open menus close and focus moves as usual.
                Ok(false)
            }
            Input::PointerMove(p) => {
                let Some(m) = &mut self.marquee else {
                    return Ok(false);
                };
                m.now = p;
                if !m.active && (p[0] - m.start[0]).abs().max((p[1] - m.start[1]).abs()) < THRESHOLD
                {
                    return Ok(true);
                }
                m.active = true;
                let rect = m.rect();
                let mut selected = m.base.clone();
                for i in self.page_range() {
                    if self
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
                // Let the scene finish its own press, such as releasing pointer capture.
                Ok(false)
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
            bounds: m.rect(),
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
        assert!(!send(&mut app, Input::PointerDown(start)));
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
        };
        assert_eq!(m.rect(), Rect::new(10.0, 40.0, 40.0, 50.0));
    }
}

use super::*;
use crate::design::glyph;
impl Files {
    pub fn matches(&self) -> Vec<(u64, &'static str)> {
        let query = self.input.to_lowercase();
        let mut rows = COMMANDS
            .iter()
            .copied()
            .filter(|(_, label)| {
                query
                    .split_whitespace()
                    .all(|word| label.to_lowercase().contains(word))
            })
            .collect::<Vec<_>>();
        rows.sort_by_key(|(id, _)| self.prefs.recent.iter().position(|n| id == n).unwrap_or(99));
        rows
    }
    pub fn palette(&self, ctx: &AppContext) -> AppResult<Element> {
        let [w, h] = ctx.inner_size();
        let height = (h - 60.).min(490.);
        let gray = self.ink();
        let field = Element::new(
            71,
            Widget::TextInput(TextEdit::new(&self.input)?.with_placeholder("Type a command...")?),
        )
        .class("query")
        .layout(Layout::new().width(Length::Fill).height(Length::Px(40.)));
        let row = |id, children, height| {
            panel(id, Flow::Row, children).layout(Layout {
                width: Length::Fill,
                height: Length::Px(height),
                flow: Flow::Row,
                gap: 8.,
                align: Align::Center,
                ..Default::default()
            })
        };
        let mut header = row(
            72,
            vec![
                glyph(73, "Search", gray, 16.),
                field,
                btn(74, "Esc")
                    .class("crumb")
                    .layout(Layout::new().width(Length::Px(38.))),
            ],
            55.,
        )
        .class("palette-head");
        header.paint_surface = true;
        let results = self.matches();
        let mut rows = vec![];
        let recent = results
            .iter()
            .take_while(|(id, _)| self.prefs.recent.contains(id))
            .count();
        let start = self
            .highlight
            .saturating_sub(((height - 167.) / 40.) as usize);
        for (i, (id, command)) in results.iter().copied().enumerate().skip(start) {
            if i == start || i == recent {
                rows.push(
                    text(
                        3000 + i as u64,
                        if i < recent {
                            "Recently used"
                        } else {
                            "Commands"
                        },
                    )
                    .class("group"),
                )
            }
            let (title, key) = command.split_once("   ").unwrap_or((command, ""));
            let icon = match id {
                19 => "Terminal",
                38 => "Undo tree",
                41 | 54 => "Sort",
                29 => "Hidden",
                16 => "New file",
                17 => "Rename",
                23 | 24 => "Trash",
                25 => "Back",
                26 => "Forward",
                31 => "Search",
                52 => "Volumes",
                _ => title,
            };
            let mut line = row(
                200 + id,
                vec![
                    glyph(50000 + id, icon, gray, 15.),
                    text(51000 + id, title)
                        .class("place-name")
                        .layout(Layout::new().width(Length::Fill)),
                    text(52000 + id, key)
                        .class("keycap")
                        .layout(Layout::new().width(Length::Px(120.))),
                ],
                36.,
            );
            line.paint_surface = true;
            line.widget = Widget::Selectable {
                label: String::new(),
                selected: self.highlight == i,
            };
            rows.push(line.class("command").class(if self.highlight == i {
                "highlight"
            } else {
                "normal"
            }));
        }
        if rows.is_empty() {
            rows.push(text(140, "No matching commands").class("group"))
        }
        let list = panel(75, Flow::Column, rows).layout(Layout {
            width: Length::Fill,
            gap: 4.,
            ..Default::default()
        });
        let mut footer = panel(
            77,
            Flow::Grid { columns: 3 },
            vec![
                text(78, "↑ ↓ Navigate").class("hint"),
                text(79, "↵ Execute").class("middle"),
                text(80, "Esc Dismiss").class("right"),
            ],
        )
        .class("palette-foot");
        footer.paint_surface = true;
        let card = Element::new(81, Widget::Panel)
            .class("palette")
            .layout(Layout {
                width: Length::Px((w - 40.).min(736.)),
                height: Length::Px(height),
                gap: 5.,
                ..Default::default()
            })
            .children(vec![header, scroll(76, list), footer]);
        Ok(panel(1, Flow::Column, vec![card]).layout(Layout {
            width: Length::Fill,
            height: Length::Fill,
            align: Align::Center,
            padding_edges: Some(Insets::symmetric((h - height) * 0.5, 0.)),
            ..Default::default()
        }))
    }
}

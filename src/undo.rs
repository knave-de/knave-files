//! Undo history popup: every recorded state as one compact row of a tree, over a
//! dimmed view. Clicking a row (or Enter on the highlighted one) asks for
//! confirmation inside the popup, then runs `Job::Branch`.
use super::*;
use ops::{HistoryTree, Reach, StateNode};
use std::cell::Cell as Memo;

const BASE: u64 = 8_700_000_000;
const WRAP: u64 = BASE;
const SCRIM: u64 = BASE + 1;
const CARD: u64 = BASE + 2;
const CANCEL: u64 = BASE + 3;
const GO: u64 = BASE + 4;
const CLOSE: u64 = BASE + 5;
const ROW: u64 = BASE + 1_000;
const PART: u64 = BASE + 100_000;
const ROW_H: f32 = 28.;
const LANE: f32 = 16.;
/// Branch columns drawn at most; deeper ones are cut from the left.
const LANES: usize = 8;
/// States listed in the confirmation sentence before "and N more".
const LISTED: usize = 4;

/// What one lane cell of a row draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Blank,
    /// A branch further down continues past this row: │
    Trunk,
    /// This row starts a branch and more follow it: ├
    Tee,
    /// This row starts the last branch: └
    Elbow,
}

/// Where a state sits in the drawn tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Columns to the left of the state's dot. Only a fork indents its branches,
    /// so a plain run of states stays in one column.
    pub depth: usize,
    /// Guide cells for columns `0..depth`.
    pub cells: Vec<Cell>,
    /// A line arrives from the previous state of the same run.
    pub up: bool,
    /// A line leaves toward the next state of the run, or into the branches below.
    pub down: bool,
}

/// Drawing information for each node of `tree`, in the same order.
pub fn lines(tree: &HistoryTree) -> Vec<Line> {
    let index: HashMap<u64, usize> = tree
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id, i))
        .collect();
    let mut children: HashMap<u64, Vec<u64>> = HashMap::new();
    for n in tree.nodes.iter().filter(|n| n.id != 0) {
        children.entry(n.parent).or_default().push(n.id);
    }
    let forks = |id: u64| children.get(&id).is_some_and(|c| c.len() > 1);
    let mut depth: HashMap<u64, usize> = HashMap::new();
    let mut out = Vec::with_capacity(tree.nodes.len());
    for n in &tree.nodes {
        let d = if n.id == 0 {
            0
        } else {
            depth.get(&n.parent).copied().unwrap_or(0) + forks(n.parent) as usize
        };
        depth.insert(n.id, d);
        let mut cells = vec![Cell::Blank; d];
        let mut x = n.id;
        while x != 0 {
            let Some(node) = index.get(&x).map(|i| &tree.nodes[*i]) else {
                break;
            };
            let p = node.parent;
            if forks(p) {
                let last = children[&p].last() == Some(&x);
                cells[depth[&p]] = match (x == n.id, last) {
                    (true, false) => Cell::Tee,
                    (true, true) => Cell::Elbow,
                    (false, false) => Cell::Trunk,
                    (false, true) => Cell::Blank,
                };
            }
            x = p;
        }
        out.push(Line {
            depth: d,
            cells,
            up: n.id != 0 && !forks(n.parent),
            down: children.contains_key(&n.id),
        });
    }
    out
}

/// The steps `Job::Branch(target)` would take: (state, undo) pairs, undone states first.
pub fn plan(tree: &HistoryTree, target: u64) -> Vec<(u64, bool)> {
    let path = |mut id: u64| {
        let mut p = vec![];
        while id != 0 && p.len() <= tree.nodes.len() {
            p.push(id);
            id = tree.get(id).map_or(0, |n| n.parent);
        }
        p.reverse();
        p
    };
    let (from, to) = (path(tree.current), path(target));
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut route: Vec<_> = from[shared..].iter().rev().map(|id| (*id, true)).collect();
    if shared == from.len() && tree.partial {
        route.push((tree.current, false))
    }
    route.extend(to[shared..].iter().map(|id| (*id, false)));
    route
}

/// The warning shown before travelling to `target`.
pub fn warning(tree: &HistoryTree, target: u64) -> String {
    let route = plan(tree, target);
    let names = |undo: bool| -> (usize, String) {
        let all: Vec<String> = route
            .iter()
            .filter(|(_, u)| *u == undo)
            .filter_map(|(id, _)| tree.get(*id).map(StateNode::sentence))
            .collect();
        let mut text = all
            .iter()
            .take(LISTED)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        if all.len() > LISTED {
            text.push_str(&format!(", and {} more", all.len() - LISTED))
        }
        (all.len(), text)
    };
    let noun = |n| if n == 1 { "operation" } else { "operations" };
    let ((undone, undo), (redone, redo)) = (names(true), names(false));
    match (undone, redone) {
        (0, 0) => "Nothing to change: the files are already in this state.".into(),
        (n, 0) => format!(
            "⚠ Go back to this state? This will undo {n} {}: {undo}",
            noun(n)
        ),
        (0, n) => format!(
            "⚠ Go forward to this state? This will redo {n} {}: {redo}",
            noun(n)
        ),
        (u, r) => format!(
            "⚠ Switch to this state? This will undo {u} {} ({undo}), then redo {r} {} ({redo})",
            noun(u),
            noun(r)
        ),
    }
}

/// "08:59" for today, "Dec 19" for any other day.
pub fn when(time: u64, now: chrono::DateTime<chrono::Local>) -> String {
    let Some(t) = chrono::DateTime::from_timestamp(time as i64, 0).filter(|_| time > 0) else {
        return String::new();
    };
    let t = t.with_timezone(&chrono::Local);
    if t.date_naive() == now.date_naive() {
        t.format("%H:%M").to_string()
    } else {
        t.format("%b %-d").to_string()
    }
}

pub struct Popup {
    /// Where the history lives; jobs started from here act on it.
    pub dir: PathBuf,
    tree: HistoryTree,
    lines: Vec<Line>,
    /// Row (index into `tree.nodes`) under the keyboard highlight.
    highlight: usize,
    /// First row shown when the list is taller than the card.
    top: Memo<usize>,
    /// State waiting for the user to confirm travelling to it.
    confirm: Option<u64>,
    notice: Option<String>,
    /// Why the history could not be read, or why the job could not start.
    error: Option<String>,
}

impl Popup {
    pub fn open(dir: &Path) -> Self {
        match ops::history_tree(dir) {
            Ok(tree) => Self::with_tree(dir, tree, None),
            Err(e) => Self::with_tree(dir, HistoryTree::default(), Some(e.to_string())),
        }
    }
    pub fn with_tree(dir: &Path, tree: HistoryTree, error: Option<String>) -> Self {
        Self {
            dir: dir.to_owned(),
            highlight: tree
                .nodes
                .iter()
                .position(|n| n.id == tree.current)
                .unwrap_or(0),
            lines: lines(&tree),
            tree,
            top: Memo::new(0),
            confirm: None,
            notice: None,
            error,
        }
    }
    #[cfg(test)]
    pub fn confirming(&self) -> Option<u64> {
        self.confirm
    }
    pub fn highlighted(&self) -> Option<u64> {
        self.tree.nodes.get(self.highlight).map(|n| n.id)
    }
    pub fn set_error(&mut self, error: String) {
        self.error = Some(error)
    }
    fn clickable(node: &StateNode) -> bool {
        matches!(node.reach, Reach::Reachable | Reach::Resume)
    }
    /// A row was chosen: ask before going there, or explain why that can't be done.
    pub fn choose(&mut self, id: u64) {
        let Some(i) = self.tree.nodes.iter().position(|n| n.id == id) else {
            return;
        };
        self.highlight = i;
        self.notice = None;
        self.error = None;
        let node = &self.tree.nodes[i];
        match node.reach {
            Reach::Reachable | Reach::Resume => self.confirm = Some(id),
            Reach::Current => {
                self.confirm = None;
                self.notice = Some("The files are already in this state.".into())
            }
            Reach::Boundary => {
                self.confirm = None;
                self.notice = Some("This state holds a step that can't be reversed.".into())
            }
            Reach::Locked => {
                self.confirm = None;
                self.notice = Some("An irreversible step lies between here and that state.".into())
            }
        }
    }
    pub fn cancel_confirm(&mut self) -> bool {
        self.notice = None;
        self.confirm.take().is_some()
    }
    pub fn step(&mut self, delta: isize) {
        let n = self.tree.nodes.len();
        if n > 0 {
            self.highlight = self.highlight.saturating_add_signed(delta).min(n - 1);
            self.notice = None
        }
    }

    fn tooltip(&self, node: &StateNode) -> String {
        let mut tip = vec![node.label()];
        if node.time > 0
            && let Some(t) = chrono::DateTime::from_timestamp(node.time as i64, 0)
        {
            tip.push(
                t.with_timezone(&chrono::Local)
                    .format("%b %-d, %Y  %H:%M:%S")
                    .to_string(),
            );
        }
        tip.extend(node.details.iter().map(|d| format!("• {d}")));
        tip.push(
            match node.reach {
                Reach::Current => "You are here",
                Reach::Resume => "Interrupted here. Click to finish it",
                Reach::Reachable => "Click to go to this state",
                Reach::Locked => "Unavailable: an irreversible step is in the way",
                Reach::Boundary => "Unavailable: holds a step that can't be reversed",
            }
            .into(),
        );
        tip.join("\n")
    }

    fn cell(&self, id: u64, shapes: Vec<Element>) -> Element {
        Element::new(id, Widget::Panel)
            .without_surface()
            .layout(Layout {
                flow: Flow::Overlay,
                width: Length::Px(LANE),
                height: Length::Px(ROW_H),
                align: Align::Center,
                gap: 0.,
                ..Default::default()
            })
            .children(shapes)
    }
    fn bar(id: u64, vertical: bool, half: Option<f32>) -> Element {
        // `half` is -1 for the top half of the row, +1 for the bottom half.
        let layout = if vertical {
            let height = if half.is_some() { ROW_H / 2. } else { ROW_H };
            Layout::new()
                .width(Length::Px(1.))
                .height(Length::Px(height))
        } else {
            Layout::new()
                .width(Length::Px(LANE / 2.))
                .height(Length::Px(1.))
        };
        Element::new(id, Widget::Panel)
            .class("guide")
            .layout(Layout {
                offset: if vertical {
                    [0., half.unwrap_or(0.) * ROW_H / 4.]
                } else {
                    [LANE / 4., 0.]
                },
                ..layout
            })
    }

    fn row(&self, i: usize, now: chrono::DateTime<chrono::Local>) -> Element {
        let node = &self.tree.nodes[i];
        let line = &self.lines[i];
        let id = |k: usize| PART + i as u64 * 200 + k as u64;
        let mut children = vec![];
        let skip = line.depth.saturating_sub(LANES);
        for (col, cell) in line.cells.iter().enumerate().skip(skip) {
            let shapes = match cell {
                Cell::Blank => vec![],
                Cell::Trunk => vec![Self::bar(id(col * 4), true, None)],
                Cell::Tee => vec![
                    Self::bar(id(col * 4), true, None),
                    Self::bar(id(col * 4 + 1), false, None),
                ],
                Cell::Elbow => vec![
                    Self::bar(id(col * 4), true, Some(-1.)),
                    Self::bar(id(col * 4 + 1), false, None),
                ],
            };
            children.push(self.cell(id(col * 4 + 2), shapes));
        }
        let mut shapes = vec![];
        if line.up {
            shapes.push(Self::bar(id(150), true, Some(-1.)))
        }
        if line.down {
            shapes.push(Self::bar(id(151), true, Some(1.)))
        }
        let now_here = matches!(node.reach, Reach::Current | Reach::Resume);
        let size = if now_here { 10. } else { 8. };
        shapes.push(
            Element::new(id(152), Widget::Panel)
                .class(if now_here { "dot-now" } else { "dot" })
                .layout(
                    Layout::new()
                        .width(Length::Px(size))
                        .height(Length::Px(size)),
                ),
        );
        children.push(self.cell(id(153), shapes));
        children.push(
            text(id(154), node.label())
                .class(if now_here { "hnow" } else { "hname" })
                .text_wrap(knave_ui::TextWrap::None)
                .ellipsize(true)
                .layout(Layout {
                    width: Length::Fill,
                    margin: Insets {
                        left: 6.,
                        ..Default::default()
                    },
                    ..Default::default()
                }),
        );
        children.push(
            text(id(155), when(node.time, now))
                .class("when")
                .layout(Layout::new().width(Length::Px(56.))),
        );
        let mut row = panel(ROW + i as u64, Flow::Row, children)
            .class("hrow")
            .layout(Layout {
                flow: Flow::Row,
                width: Length::Fill,
                height: Length::Px(ROW_H),
                align: Align::Center,
                gap: 0.,
                ..Default::default()
            })
            .tooltip(self.tooltip(node));
        row.paint_surface = true;
        row.widget = Widget::Selectable {
            label: String::new(),
            selected: i == self.highlight,
        };
        if i == self.highlight {
            row = row.class("highlight")
        }
        if self.confirm == Some(node.id) {
            row = row.class("target")
        }
        if !Self::clickable(node) && !now_here {
            row = row.class("dim")
        }
        row
    }

    /// The popup's card, centered over the main view by `Files::with_undo`.
    pub fn view(&self, ctx: &AppContext, history_error: Option<&str>) -> Element {
        let [w, h] = ctx.inner_size();
        let now = chrono::Local::now();
        let header = panel(
            BASE + 10,
            Flow::Row,
            vec![
                text(BASE + 11, "Undo history")
                    .class("heading")
                    .layout(Layout::new().width(Length::Fill)),
                btn(CLOSE, "Close   Esc").layout(Layout::new().width(Length::Px(112.))),
            ],
        )
        .class("palette-head");
        let mut children = vec![header];
        let problem = self.error.as_deref().or(history_error);
        if let Some(error) = problem {
            children.push(
                text(
                    BASE + 12,
                    format!("{error}\nResolve the problem, then choose a state to retry."),
                )
                .class("warn"),
            )
        }
        // Rows that fit once the header, footer, padding and any strips are accounted for.
        let chrome = 150.
            + if self.confirm.is_some() { 130. } else { 0. }
            + if problem.is_some() { 70. } else { 0. };
        let fit = (((h - 48. - chrome) / ROW_H).floor().max(3.)) as usize;
        let total = self.tree.nodes.len();
        let fit = fit.min(total.max(1));
        let mut top = self.top.get().min(total.saturating_sub(fit));
        if self.highlight < top {
            top = self.highlight
        } else if self.highlight >= top + fit {
            top = self.highlight + 1 - fit
        }
        self.top.set(top);
        let rows: Vec<Element> = if total == 0 {
            vec![text(BASE + 13, "No file operations yet").class("group")]
        } else {
            (top..top + fit).map(|i| self.row(i, now)).collect()
        };
        children.push(panel(BASE + 20, Flow::Column, rows).layout(Layout {
            width: Length::Fill,
            gap: 0.,
            ..Default::default()
        }));
        if let Some(target) = self.confirm {
            children.push(
                panel(
                    BASE + 30,
                    Flow::Column,
                    vec![
                        text(BASE + 31, warning(&self.tree, target)).class("warn-text"),
                        panel(
                            BASE + 32,
                            Flow::Row,
                            vec![
                                btn(CANCEL, "Cancel   Esc")
                                    .layout(Layout::new().width(Length::Px(124.))),
                                btn(GO, "Go to state   ↵")
                                    .class("accept")
                                    .layout(Layout::new().width(Length::Px(160.))),
                            ],
                        )
                        .layout(Layout {
                            flow: Flow::Row,
                            width: Length::Fill,
                            gap: 8.,
                            justify: Justify::End,
                            ..Default::default()
                        }),
                    ],
                )
                .class("warn")
                .layout(Layout {
                    width: Length::Fill,
                    gap: 10.,
                    ..Default::default()
                }),
            )
        } else if let Some(notice) = &self.notice {
            children.push(text(BASE + 33, notice.clone()).class("hint"))
        } else {
            children.push(
                text(
                    BASE + 34,
                    "↑ ↓ Move    ↵ Go to state    Hover a row for details",
                )
                .class("hint"),
            )
        }
        Element::new(CARD, Widget::Panel)
            .class("palette")
            .layout(Layout {
                width: Length::Px((w - 48.).min(580.)),
                height: Length::Auto,
                gap: 6.,
                ..Default::default()
            })
            .children(children)
    }
}

impl Files {
    /// Opens the Undo history popup over the file view.
    pub fn open_undo(&mut self) {
        self.undo = Some(Popup::open(&state()))
    }
    /// The main view with the popup over it, the view dimmed by a scrim that closes the
    /// popup when clicked.
    pub fn with_undo(&self, main: Element, ctx: &AppContext) -> Element {
        let Some(popup) = &self.undo else {
            return main;
        };
        let scrim = Element::new(SCRIM, Widget::Button(String::new()))
            .class("scrim")
            .layout(Layout::new().width(Length::Fill).height(Length::Fill));
        let card = popup.view(ctx, self.history_error.as_deref());
        Element::new(WRAP, Widget::Panel)
            .without_surface()
            .layout(Layout {
                flow: Flow::Overlay,
                width: Length::Fill,
                height: Length::Fill,
                align: Align::Center,
                gap: 0.,
                ..Default::default()
            })
            .children(vec![main, scrim, card])
    }
    /// A click inside the popup. Anything else under the scrim closes it.
    pub fn undo_dispatch(&mut self, id: u64, ctx: &mut AppContext) -> AppResult {
        match id {
            GO => self.undo_go(ctx)?,
            CANCEL => {
                if let Some(u) = &mut self.undo {
                    u.cancel_confirm();
                }
            }
            CLOSE | SCRIM => self.undo = None,
            _ if (ROW..PART).contains(&id) => {
                if let Some(u) = &mut self.undo
                    && let Some(node) = u.tree.nodes.get((id - ROW) as usize)
                {
                    let id = node.id;
                    u.choose(id)
                }
            }
            _ => return Ok(()),
        }
        self.render(ctx)
    }
    /// Starts the move to the confirmed state and closes the popup.
    pub fn undo_go(&mut self, ctx: &mut AppContext) -> AppResult {
        let Some(u) = &self.undo else {
            return Ok(());
        };
        let Some(target) = u.confirm else {
            return Ok(());
        };
        let dir = u.dir.clone();
        match self.run_in(dir, Job::Branch(target), ctx) {
            Ok(()) => self.undo = None,
            Err(e) => {
                if let Some(u) = &mut self.undo {
                    u.confirm = None;
                    u.set_error(e.to_string())
                }
            }
        }
        Ok(())
    }
    /// Keys while the popup is open. Returns false for keys that should also act in the
    /// file view (Ctrl+Z and Ctrl+Y close the popup first).
    pub fn undo_key(&mut self, e: &KeyEvent, ctx: &mut AppContext) -> AppResult<bool> {
        use Key::*;
        let Some(u) = &mut self.undo else {
            return Ok(false);
        };
        if e.modifiers.control && !e.modifiers.alt {
            match e.key {
                Character('z' | 'Z') if e.modifiers.shift => {
                    self.undo = None;
                    self.render(ctx)?;
                    return Ok(true);
                }
                Character('z' | 'Z' | 'y' | 'Y') => {
                    self.undo = None;
                    return Ok(false);
                }
                _ => {}
            }
        }
        match e.key {
            Escape if !e.repeat => {
                if !u.cancel_confirm() {
                    self.undo = None
                }
            }
            Enter if !e.repeat => {
                if u.confirm.is_some() {
                    self.undo_go(ctx)?
                } else if let Some(id) = u.highlighted() {
                    u.choose(id)
                }
            }
            Up | Down if u.confirm.is_none() => u.step(if e.key == Up { -1 } else { 1 }),
            Home if u.confirm.is_none() => u.step(isize::MIN / 2),
            End if u.confirm.is_none() => u.step(isize::MAX / 2),
            _ => return Ok(true),
        }
        self.render(ctx)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ops::Op;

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

    fn run(dir: &Path, job: Job) {
        ops::work(dir, job, &ops::Progress::default()).unwrap();
    }
    /// Starting state → 1 common → 2 left → 3 leaf, and a second branch off 1:
    /// 4 right → 5 other. The files are left in state 5.
    fn branching(dir: &Path, files: &Path) {
        let create = |name: &str| run(dir, Job::Run(vec![Op::Create(files.join(name), false)]));
        create("common");
        create("left");
        create("leaf");
        run(dir, Job::Branch(1));
        create("right");
        create("other");
    }
    fn press(app: &mut Files, ctx: &mut AppContext, key: Key) {
        let e = KeyEvent::new(key, true, false, KeyModifiers::default());
        assert!(app.key_event(&e, ctx).unwrap());
    }

    #[test]
    fn tree_builder_orders_and_indents_a_branching_history() {
        let tmp = tempfile::tempdir().unwrap();
        let (hist, files) = (tmp.path().join("h"), tmp.path().join("f"));
        fs::create_dir_all(&files).unwrap();
        branching(&hist, &files);
        let tree = ops::history_tree(&hist).unwrap();
        let ids: Vec<u64> = tree.nodes.iter().map(|n| n.id).collect();
        assert_eq!(ids, [0, 1, 2, 3, 4, 5], "each state follows its parent");
        let l = lines(&tree);
        // 0 → 1 is a plain run; 1 forks into 2 → 3 and 4 → 5.
        let depth: Vec<usize> = l.iter().map(|l| l.depth).collect();
        assert_eq!(depth, [0, 0, 1, 1, 1, 1]);
        assert_eq!(l[2].cells, [Cell::Tee], "first branch starts with ├");
        assert_eq!(l[3].cells, [Cell::Trunk], "its second state keeps │");
        assert_eq!(l[4].cells, [Cell::Elbow], "last branch starts with └");
        assert_eq!(l[5].cells, [Cell::Blank], "nothing below it needs │");
        assert!(!l[0].up && l[0].down);
        assert!(l[1].up && l[1].down);
        assert!(!l[2].up, "a branch head is reached by its connector");
        assert!(l[3].up && !l[3].down && l[5].up && !l[5].down);
        let node = tree.get(5).unwrap();
        assert_eq!(node.label(), "Create other");
        assert_eq!(tree.get(0).unwrap().label(), "Starting state");
        assert_eq!(tree.get(5).unwrap().reach, Reach::Current);
        assert_eq!(tree.get(3).unwrap().reach, Reach::Reachable);
    }

    #[test]
    fn plan_and_warning_describe_the_route() {
        let tmp = tempfile::tempdir().unwrap();
        let (hist, files) = (tmp.path().join("h"), tmp.path().join("f"));
        fs::create_dir_all(&files).unwrap();
        branching(&hist, &files);
        let tree = ops::history_tree(&hist).unwrap();
        assert_eq!(plan(&tree, 1), [(5, true), (4, true)]);
        assert_eq!(
            plan(&tree, 3),
            [(5, true), (4, true), (2, false), (3, false)]
        );
        let back = warning(&tree, 1);
        assert!(back.starts_with("⚠ Go back to this state?"), "{back}");
        assert!(
            back.contains("undo 2 operations: Create other, Create right"),
            "{back}"
        );
        let across = warning(&tree, 3);
        assert!(across.contains("Switch to this state?"), "{across}");
        assert!(across.contains("undo 2 operations (Create other, Create right), then redo 2 operations (Create left, Create leaf)"), "{across}");
        run(&hist, Job::Branch(0));
        let tree = ops::history_tree(&hist).unwrap();
        let forward = warning(&tree, 2);
        assert!(
            forward.starts_with("⚠ Go forward to this state?"),
            "{forward}"
        );
        assert!(
            forward.contains("redo 2 operations: Create common, Create left"),
            "{forward}"
        );
    }

    #[test]
    fn times_show_the_clock_today_and_the_date_otherwise() {
        use chrono::TimeZone;
        let now = chrono::Local
            .with_ymd_and_hms(2026, 12, 19, 18, 0, 0)
            .unwrap();
        let at = |d, h, m| {
            chrono::Local
                .with_ymd_and_hms(2026, 12, d, h, m, 0)
                .unwrap()
                .timestamp() as u64
        };
        assert_eq!(when(at(19, 8, 59), now), "08:59");
        assert_eq!(when(at(8, 8, 59), now), "Dec 8");
        assert_eq!(when(0, now), "");
    }

    #[test]
    fn clicking_a_row_asks_first_and_confirming_runs_the_branch_job() {
        let tmp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        let (hist, files) = (tmp.path().join("h"), tmp.path().join("f"));
        fs::create_dir_all(&files).unwrap();
        branching(&hist, &files);
        let mut app = new_files(files.canonicalize().unwrap(), None).unwrap();
        let mut ctx = AppContext::headless([1000.0, 670.0], 1.0);
        app.undo = Some(Popup::open(&hist));
        app.render(&mut ctx).unwrap();
        app.scene.layout(ctx.inner_size(), &mut Metrics);
        // The card and one row per state are on screen over the file view.
        assert!(app.scene.bounds(ElementId(CARD)).is_some());
        for i in 0..6 {
            assert!(app.scene.bounds(ElementId(ROW + i)).is_some(), "row {i}");
        }
        let row = app.scene.bounds(ElementId(ROW + 1)).unwrap();
        assert!((row.height - ROW_H).abs() < 0.5, "rows are compact");
        // Click state 1 ("Create common"): only a warning appears.
        app.action(Action::Activated(ElementId(ROW + 1)), &mut ctx)
            .unwrap();
        assert_eq!(app.undo.as_ref().unwrap().confirming(), Some(1));
        assert!(app.workers.is_empty(), "no job before confirmation");
        assert!(files.join("other").exists());
        app.scene.layout(ctx.inner_size(), &mut Metrics);
        assert!(
            app.scene.bounds(ElementId(GO)).is_some(),
            "Go to state shown"
        );
        // Esc cancels the confirmation first, then closes the popup.
        press(&mut app, &mut ctx, Key::Escape);
        assert_eq!(app.undo.as_ref().unwrap().confirming(), None);
        assert!(app.workers.is_empty());
        // Arrows move the highlight and Enter asks again.
        for _ in 0..3 {
            press(&mut app, &mut ctx, Key::Down);
        }
        assert_eq!(app.undo.as_ref().unwrap().highlighted(), Some(4));
        press(&mut app, &mut ctx, Key::Enter);
        assert_eq!(app.undo.as_ref().unwrap().confirming(), Some(4));
        assert!(app.workers.is_empty());
        // Clicking [Go to state] issues Job::Branch and closes the popup.
        app.action(Action::Activated(ElementId(GO)), &mut ctx)
            .unwrap();
        assert!(app.undo.is_none());
        assert_eq!(app.workers.len(), 1);
        assert_eq!(app.workers[0].name, "Switch to state #4");
        assert!(app.workers[0].history);
        let result = app.workers[0]
            .rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        result.unwrap();
        assert!(files.join("right").exists() && !files.join("other").exists());
    }

    #[test]
    fn enter_confirms_and_blocked_rows_only_explain() {
        let tmp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        let (hist, files) = (tmp.path().join("h"), tmp.path().join("f"));
        fs::create_dir_all(&files).unwrap();
        branching(&hist, &files);
        let mut app = new_files(files.canonicalize().unwrap(), None).unwrap();
        let mut ctx = AppContext::headless([1000.0, 670.0], 1.0);
        app.undo = Some(Popup::open(&hist));
        app.render(&mut ctx).unwrap();
        // The current state is highlighted and can't be chosen.
        assert_eq!(app.undo.as_ref().unwrap().highlighted(), Some(5));
        press(&mut app, &mut ctx, Key::Enter);
        assert_eq!(app.undo.as_ref().unwrap().confirming(), None);
        press(&mut app, &mut ctx, Key::Home);
        press(&mut app, &mut ctx, Key::Enter);
        assert_eq!(app.undo.as_ref().unwrap().confirming(), Some(0));
        press(&mut app, &mut ctx, Key::Enter);
        assert!(app.undo.is_none());
        assert_eq!(app.workers[0].name, "Switch to state #0");
        app.workers[0]
            .rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert!(!files.join("common").exists());
    }

    #[test]
    fn escape_and_clicks_outside_close_the_popup() {
        let tmp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        let mut app = new_files(tmp.path().canonicalize().unwrap(), None).unwrap();
        let mut ctx = AppContext::headless([1000.0, 670.0], 1.0);
        app.command(38, &mut ctx).unwrap();
        assert!(app.undo.is_some());
        app.render(&mut ctx).unwrap();
        press(&mut app, &mut ctx, Key::Escape);
        assert!(app.undo.is_none());
        app.open_undo();
        app.render(&mut ctx).unwrap();
        app.action(Action::Activated(ElementId(SCRIM)), &mut ctx)
            .unwrap();
        assert!(app.undo.is_none());
        // Ctrl+Shift+Z opens it; Ctrl+Z closes it and still undoes.
        let mods = |shift| KeyModifiers {
            control: true,
            shift,
            ..Default::default()
        };
        let e = KeyEvent::new(Key::Character('z'), true, false, mods(true));
        assert!(app.key_event(&e, &mut ctx).unwrap());
        assert!(app.undo.is_some());
        let e = KeyEvent::new(Key::Character('z'), true, false, mods(false));
        app.key_event(&e, &mut ctx).unwrap();
        assert!(app.undo.is_none());
    }

    #[test]
    fn the_popup_paints_guides_and_dims_the_view() {
        use knave_ui::DisplayCommand;
        let tmp = tempfile::tempdir().unwrap();
        let (hist, files) = (tmp.path().join("h"), tmp.path().join("f"));
        fs::create_dir_all(&files).unwrap();
        branching(&hist, &files);
        let mut app = new_files(files.canonicalize().unwrap(), None).unwrap();
        let mut ctx = AppContext::headless([1000.0, 670.0], 1.0);
        app.undo = Some(Popup::open(&hist));
        app.render(&mut ctx).unwrap();
        let size = ctx.inner_size();
        app.scene.layout(size, &mut Metrics);
        let scrim = app.scene.bounds(ElementId(SCRIM)).unwrap();
        assert_eq!([scrim.width, scrim.height], size);
        let card = app.scene.bounds(ElementId(CARD)).unwrap();
        assert!(
            card.x > 0. && card.x + card.width < size[0],
            "card is centered"
        );
        let guide = app.scene.bounds(ElementId(PART + 2 * 200)).unwrap();
        assert_eq!(guide.width, 1.);
        // Each row keeps its dot, name and time inside its own bounds.
        let row = app.scene.bounds(ElementId(ROW + 3)).unwrap();
        for k in [153, 154, 155] {
            let part = app.scene.bounds(ElementId(PART + 3 * 200 + k)).unwrap();
            assert!(
                part.x >= row.x && part.x + part.width <= row.x + row.width + 0.5,
                "{k}"
            );
            assert!(
                part.y >= row.y && part.y + part.height <= row.y + row.height + 0.5,
                "{k}"
            );
        }
        let time = app.scene.bounds(ElementId(PART + 3 * 200 + 155)).unwrap();
        assert!(
            (time.x + time.width - (row.x + row.width)).abs() <= 12.,
            "time hugs the right edge"
        );
        let list = app.scene.display_list(size, &mut Metrics);
        let filled = |b: knave_ui::Rect| {
            list.commands.iter().any(|c| {
                matches!(c, DisplayCommand::Shape { bounds, paint, .. }
                    if *bounds == b && paint.fill.is_some_and(|f| f.alpha > 0))
            })
        };
        assert!(filled(guide), "tree guides are painted");
        assert!(filled(scrim), "the view is dimmed");
    }
}

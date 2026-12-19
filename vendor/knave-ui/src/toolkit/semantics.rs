use super::*;

/// Semantic roles are independent of paint and are available to platform adapters.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Role {
    /// Generic container or grouping element.
    #[default]
    Group,
    /// Static text or paragraph block.
    Text,
    /// Section or page heading.
    Heading,
    /// Interactive push button or disclosure trigger.
    Button,
    /// Navigational hyperlink.
    Link,
    /// Binary or tri-state check box.
    Checkbox,
    /// On/off toggle switch.
    Switch,
    /// Range slider or split-pane divider.
    Slider,
    /// Single-line or multiline text input field.
    TextInput,
    /// Masked password entry field.
    PasswordInput,
    /// Control that opens a popup or context menu.
    MenuButton,
    /// Selectable item inside a popup menu or combo-box list.
    MenuItem,
    /// Filterable text input paired with a suggestion list.
    ComboBox,
    /// Tab strip container.
    TabList,
    /// Single tab inside a [`Role::TabList`].
    Tab,
    /// Navigation landmark (for example breadcrumbs or pagination).
    Navigation,
    /// Mutually exclusive group of radio-style controls.
    RadioGroup,
    /// Single option inside a [`Role::RadioGroup`].
    Radio,
    /// List container.
    List,
    /// Item inside a [`Role::List`].
    ListItem,
    /// Two-dimensional grid container.
    Grid,
    /// Cell inside a [`Role::Grid`].
    GridCell,
    /// Hierarchical tree container.
    Tree,
    /// Expandable node inside a [`Role::Tree`].
    TreeItem,
    /// Tabular data container with headers and rows.
    Table,
    /// Row inside a [`Role::Table`].
    Row,
    /// Column header cell inside a [`Role::Table`].
    ColumnHeader,
    /// Determinate or indeterminate progress indicator.
    Progress,
    /// Live status badge or notification toast.
    Status,
    /// High-priority alert message.
    Alert,
    /// Graphic, icon, or snapshot image.
    Image,
    /// Modal or non-modal popup dialog.
    Dialog,
}

/// Optional semantic metadata attached to an [`Element`].
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Semantics {
    /// Explicit semantic [`Role`] overriding the widget's inferred role.
    pub role: Option<Role>,
    /// Heading level for level-specific styling and semantic metadata.
    pub heading_level: Option<crate::HeadingLevel>,
    /// Accessible name overriding the element's label text.
    pub name: Option<String>,
    /// Accessible description (defaults to input placeholder text when omitted).
    pub description: Option<String>,
    /// Target element controlled by this widget (for example an active tab's panel).
    pub controls: Option<ElementId>,
    /// Marks the active item in a navigation or breadcrumb set.
    pub current: bool,
    /// Marks an input whose current value failed validation.
    pub invalid: bool,
    /// Marks an element currently performing asynchronous work.
    pub busy: bool,
}
impl Semantics {
    /// Construct empty semantic metadata ready for fluent builder configuration.
    pub fn new() -> Self {
        Self::default()
    }
    /// Set the semantic [`Role`].
    pub fn role(mut self, role: Role) -> Self {
        self.role = Some(role);
        self
    }
    /// Set the semantic [`HeadingLevel`](crate::HeadingLevel).
    pub fn heading_level(mut self, level: crate::HeadingLevel) -> Self {
        self.heading_level = Some(level);
        self
    }
    /// Set the accessible name.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// Set the accessible description.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
    /// Associate this element with the element ID it controls.
    pub fn controls(mut self, controls: ElementId) -> Self {
        self.controls = Some(controls);
        self
    }
    /// Mark whether this element represents the current item.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }
    /// Mark whether this element is in an invalid state.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }
    /// Mark whether this element is in a busy/loading state.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
}

/// Renderer-independent semantic snapshot of one visible element in [`Scene::accessibility`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct AccessibleNode {
    /// Retained element ID.
    pub id: ElementId,
    /// Parent element ID within the active modal scope, if any.
    pub parent: Option<ElementId>,
    /// Semantic role.
    pub role: Role,
    /// Accessible name (empty or masked for password inputs).
    pub name: String,
    /// Optional accessible description or input placeholder.
    pub description: Option<String>,
    /// Controlled element ID, if configured.
    pub controls: Option<ElementId>,
    /// Laid-out bounds in logical scene pixels.
    pub bounds: Rect,
    /// Whether interaction is currently disabled.
    pub disabled: bool,
    /// Whether this node holds keyboard focus.
    pub focused: bool,
    /// Whether this node is selected.
    pub selected: bool,
    /// Expansion state for disclosures, menus, dropdowns, and combo boxes.
    pub expanded: Option<bool>,
    /// Check state for checkboxes and switches.
    pub checked: Option<CheckState>,
    /// Whether this node represents the current item.
    pub current: bool,
    /// Whether validation failed on this node.
    pub invalid: bool,
    /// Whether this node or its progress indicator is busy.
    pub busy: bool,
    /// Whether this element acts as a drag-and-drop source.
    pub draggable: bool,
    /// Whether this element accepts dropped drag payloads.
    pub drop_target: bool,
    /// Numeric value for sliders, splitters, and determinate progress bars.
    pub value: Option<f64>,
    /// Visible child items for virtualized collections and open popup menus.
    pub items: Vec<AccessibleItem>,
}

impl Scene {
    /// A bounded semantic snapshot. Hidden elements and content outside the modal
    /// scope are omitted; clipping does not remove offscreen keyboard targets.
    pub fn accessibility(&self) -> Vec<AccessibleNode> {
        let scope = self.modal_root();
        self.nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| self.visible(*i) && scope.is_none_or(|root| self.within(*i, root)))
            .map(|(i, node)| {
                let e = &node.element;
                let layout = self.effective_layout(i);
                let state = self.interaction(e.id).unwrap();
                let role = e.semantics.role.unwrap_or_else(|| match e.widget {
                    Widget::Pagination { .. } => Role::Navigation,
                    Widget::Collection(ref c) => match c.kind {
                        CollectionKind::List => Role::List,
                        CollectionKind::IconGrid { .. } => Role::Grid,
                        CollectionKind::Tree => Role::Tree,
                        CollectionKind::Table { .. } => Role::Table,
                    },
                    Widget::Toast { .. } => Role::Status,
                    Widget::Progress { .. } | Widget::Spinner => Role::Progress,
                    Widget::Text(_) | Widget::Paragraph(_) => Role::Text,
                    Widget::Button(_) | Widget::Draggable(_) => Role::Button,
                    Widget::Checkbox { .. } | Widget::MixedCheckbox { .. } => Role::Checkbox,
                    Widget::Link { .. } => Role::Link,
                    Widget::Toggle { .. } => Role::Switch,
                    Widget::Slider(_) | Widget::Splitter(_) => Role::Slider,
                        Widget::Disclosure { .. } => Role::Button,
                    Widget::TextInput(ref edit) if edit.mode() == InputMode::Password => Role::PasswordInput,
                        Widget::TextInput(_) => Role::TextInput,
                    Widget::ComboBox { .. } => Role::ComboBox,
                    Widget::Menu { .. } | Widget::Dropdown { .. } | Widget::ContextMenu { .. } => Role::MenuButton,
                    Widget::Selectable { .. } => self
                        .group_for(i)
                        .map_or(Role::ListItem, |g| g.1.item_role()),
                    Widget::Image(..) | Widget::Icon(_) | Widget::TablerIcon(_) | Widget::SceneSnapshot(_) => Role::Image,
                    Widget::Popup { .. } => Role::Dialog,
                    _ => e.selection_group.map_or(Role::Group, SelectionGroup::role),
                });
                AccessibleNode {
                    id: e.id,
                    parent: node
                        .parent
                        .filter(|p| scope.is_none_or(|root| self.within(*p, root)))
                        .map(|p| self.nodes[p].element.id),
                    role,
                    name: e
                        .semantics
                        .name
                        .clone()
                        .unwrap_or_else(|| if matches!(e.widget, Widget::TextInput(_) | Widget::ComboBox { .. }) { String::new() } else { e.widget.label().to_owned() }),
                    description: e.semantics.description.clone().or_else(|| match &e.widget {
                        Widget::TextInput(edit) | Widget::ComboBox { edit, .. }
                            if !edit.placeholder().is_empty() =>
                        {
                            Some(edit.placeholder().to_owned())
                        }
                        _ => None,
                    }),
                    controls: e.semantics.controls,
                    bounds: node.bounds,
                    disabled: state.disabled,
                    focused: state.focused,
                    selected: state.selected,
                    expanded: match e.widget {
                        Widget::Menu { .. } | Widget::Dropdown { .. } | Widget::ComboBox { .. } | Widget::ContextMenu { .. } => Some(self.menu.as_ref().is_some_and(|m| m.owner == e.id)), Widget::Disclosure { expanded, .. } => Some(expanded), _ => None },
                    checked: match e.widget {
                        Widget::MixedCheckbox { state, .. } => Some(state),
                        Widget::Checkbox { checked, .. } | Widget::Toggle { checked, .. } => {
                            Some(if checked {
                                CheckState::Checked
                            } else {
                                CheckState::Unchecked
                            })
                        }
                        _ => None,
                    },
                    current: e.semantics.current,
                    invalid: e.semantics.invalid || matches!(&e.widget, Widget::TextInput(edit) if edit.validation_message().is_some()),
                    busy: e.semantics.busy || matches!(e.widget, Widget::Spinner | Widget::Progress { value: None }),
                    draggable: e.drag_source.is_some(),
                    drop_target: e.drop_target.is_some(),
                    items: match &e.widget { Widget::Collection(c) => c.accessibility(layout.insets().apply(node.bounds), node.scroll), _ => self.menu_accessibility(e.id) },
                    value: match e.widget {
                        Widget::Progress { value } => value,
                        Widget::Slider(s) | Widget::Splitter(s) => Some(s.value()),
                        _ => None,
                    },
                }
            })
            .collect()
    }
    fn menu_accessibility(&self, owner: ElementId) -> Vec<AccessibleItem> {
        let Some(menu) = &self.menu else {
            return Vec::new();
        };
        if menu.owner != owner {
            return Vec::new();
        }
        let Some(items) = self.nodes[self.indices[&owner]].element.widget.menu() else {
            return Vec::new();
        };
        let mut y = menu.bounds.y + super::input::MENU_INSET - menu.scroll;
        let mut result = Vec::new();
        for (position, item) in items.iter().enumerate() {
            let height = super::input::row_height(item);
            if let MenuItem::Option { id, label, enabled } = item {
                let bounds = Rect::new(menu.bounds.x, y, menu.bounds.width, height);
                if bounds.intersection(menu.bounds).is_some() {
                    result.push(AccessibleItem {
                        id: *id,
                        role: Role::MenuItem,
                        name: label.clone(),
                        cells: Vec::new(),
                        bounds,
                        selected: menu.highlighted == Some(position),
                        disabled: !*enabled,
                        depth: 0,
                        expanded: None,
                        position,
                        set_size: items.len(),
                    });
                }
            }
            y += height;
        }
        result
    }
}

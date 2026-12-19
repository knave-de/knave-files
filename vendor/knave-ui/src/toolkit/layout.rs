use super::*;

impl Scene {
    /// Measure and place all visible elements within logical viewport `size`.
    pub fn layout(&mut self, size: [f32; 2], text: &mut dyn TextMeasurer) {
        if size.iter().any(|s| !s.is_finite() || *s <= 0.0) {
            return;
        }
        let viewport = Rect::new(0.0, 0.0, bounded_extent(size[0]), bounded_extent(size[1]));
        if self.viewport != viewport {
            self.viewport = viewport;
            self.invalidate_layout();
        }
        if !self.layout_dirty {
            return;
        }
        if self.measure_dirty {
            self.measure_node(0, size[0], text);
        }
        let root_style = self.computed_style(self.nodes[0].element.id);
        let root_layout = self.effective_layout(0);
        let mut root_bounds = root_layout.margin.apply(viewport);
        if root_style
            .as_ref()
            .is_some_and(|style| style.width_explicit)
        {
            root_bounds.width = clamp_constraints(
                resolve(
                    root_layout.width,
                    self.nodes[0].natural[0],
                    root_bounds.width,
                ),
                root_layout.min_width,
                root_layout.max_width,
            );
        } else {
            root_bounds.width = clamp_constraints(
                root_bounds.width,
                root_layout.min_width,
                root_layout.max_width,
            );
        }
        if root_style
            .as_ref()
            .is_some_and(|style| style.height_explicit)
        {
            root_bounds.height = clamp_constraints(
                resolve(
                    root_layout.height,
                    self.nodes[0].natural[1],
                    root_bounds.height,
                ),
                root_layout.min_height,
                root_layout.max_height,
            );
        } else {
            root_bounds.height = clamp_constraints(
                root_bounds.height,
                root_layout.min_height,
                root_layout.max_height,
            );
        }
        self.arrange(0, root_bounds, Some(viewport));
        let popups: Vec<_> = self.scopes.iter().map(|(id, _)| self.indices[id]).collect();
        for i in popups {
            if self.measure_dirty {
                self.measure_node(i, size[0], text);
            }
            let n = &self.nodes[i];
            let l = self.effective_layout(i);
            let area = l.margin.apply(viewport);
            let w = clamp_constraints(
                resolve(l.width, n.natural[0], area.width),
                l.min_width,
                l.max_width,
            )
            .min(area.width);
            let h = clamp_constraints(
                resolve(l.height, n.natural[1], area.height),
                l.min_height,
                l.max_height,
            )
            .min(area.height);
            self.arrange(
                i,
                Rect::new(
                    area.x + (area.width - w) / 2.0,
                    area.y + (area.height - h) / 2.0,
                    w,
                    h,
                ),
                Some(viewport),
            );
        }
        self.order = self.build_paint_order();
        self.measure_dirty = false;
        self.layout_dirty = false;
        self.paint_dirty = true;
        self.stats.layouts += 1;
        self.refresh_drag_target_after_layout();
        self.refresh_hover_after_layout();
        self.update_menu_bounds();
    }
    fn measure_node(&mut self, i: usize, width: f32, text: &mut dyn TextMeasurer) -> [f32; 2] {
        if !self.nodes[i].element.visible {
            self.nodes[i].natural = [0.0; 2];
            return [0.0; 2];
        }
        let layout = self.effective_layout(i);
        let available = clamp_constraints(
            match layout.width {
                Length::Px(w) => w,
                Length::Percent(fraction) => {
                    (width - layout.margin.horizontal()).max(0.0) * fraction
                }
                _ => (width - layout.margin.horizontal()).max(0.0),
            },
            layout.min_width,
            layout.max_width,
        );
        let padding = layout.insets();
        let inner = bounded_extent(available - padding.horizontal()).max(1.0);
        let mut intrinsic = match &self.nodes[i].element.widget {
            Widget::Text(value) => {
                let value = value.clone();
                let style = self.computed_style(self.nodes[i].element.id).map_or_else(
                    || self.nodes[i].element.style.text.clone(),
                    |s| s.style.text,
                );
                self.nodes[i].text = text.measure(&value, &style, inner);
                self.stats.measured_texts += 1;
                self.nodes[i].text.size
            }
            Widget::Paragraph(_) => {
                let spans = self.paragraph_spans(i);
                let style = self.computed_style(self.nodes[i].element.id).map_or_else(
                    || self.nodes[i].element.style.text.clone(),
                    |s| s.style.text,
                );
                self.nodes[i].text = text.measure_spans(&spans, &style, inner);
                self.stats.measured_texts += 1;
                self.nodes[i].text.size
            }
            Widget::TextInput(edit) | Widget::ComboBox { edit, .. } => {
                let edit = edit.clone();
                let value = edit.display_text();
                let multiline = edit.mode() == InputMode::Multiline;
                let mut style = self.computed_style(self.nodes[i].element.id).map_or_else(
                    || self.nodes[i].element.style.text.clone(),
                    |s| s.style.text,
                );
                style.wrap = if multiline {
                    crate::TextWrap::WordOrGlyph
                } else {
                    crate::TextWrap::None
                };
                let width = label_content(Rect::new(0.0, 0.0, available, 0.0), layout).width;
                self.nodes[i].text = text.measure(&value, &style, width.max(1.0));
                edit.map_display_carets(&mut self.nodes[i].text);
                self.stats.measured_texts += 1;
                [160.0, if multiline { 108.0 } else { 36.0 }]
            }
            widget
                if widget.focusable()
                    && self
                        .computed_style(self.nodes[i].element.id)
                        .is_none_or(|s| s.style.text.wrap != crate::TextWrap::None)
                    && !matches!(widget, Widget::Slider(_) | Widget::Collection(_)) =>
            {
                let value = widget.display_label().to_owned();
                let reserve = widget.label_reserve();
                let area = label_content(Rect::new(0.0, 0.0, available, 0.0), layout);
                let style = self.computed_style(self.nodes[i].element.id).map_or_else(
                    || self.nodes[i].element.style.text.clone(),
                    |s| s.style.text,
                );
                self.nodes[i].text = text.measure(&value, &style, (area.width - reserve).max(1.0));
                self.stats.measured_texts += 1;
                let size = self.nodes[i].text.size;
                // Uniform/explicit padding is added below; default label insets are horizontal only.
                let implicit_padding = if layout.padding_edges.is_none() && layout.padding == 0.0 {
                    20.0
                } else {
                    0.0
                };
                [
                    (size[0] + reserve + implicit_padding).max(120.0),
                    size[1].max(36.0),
                ]
            }
            Widget::Collection(_) => [160.0, 216.0],
            Widget::SceneSnapshot(snapshot) => snapshot.size(),
            Widget::Separator => [1.0, 1.0],
            Widget::Image(..) => [64.0, 64.0],
            Widget::Icon(_) | Widget::TablerIcon(_) => [24.0, 24.0],
            Widget::Panel | Widget::Scroll | Widget::Popup { .. } => [0.0, 0.0],
            _ => [120.0, 36.0],
        };
        let children = if matches!(self.nodes[i].element.widget, Widget::Paragraph(_)) {
            Vec::new()
        } else {
            self.nodes[i].children.clone()
        };
        let active: Vec<_> = children
            .into_iter()
            .filter(|c| {
                self.nodes[*c].element.visible
                    && !matches!(self.nodes[*c].element.widget, Widget::Popup { .. })
            })
            .collect();
        let child_width = if let Flow::Grid { columns } = layout.flow {
            ((inner - layout.gap * (columns - 1) as f32) / columns as f32).max(1.0)
        } else {
            inner
        };
        let mut sizes: Vec<_> = active
            .iter()
            .map(|c| self.measure_node(*c, child_width, text))
            .collect();
        // Fill children must shape at the width they will actually receive.
        if layout.flow == Flow::Row {
            let fixed: f32 = active
                .iter()
                .zip(&sizes)
                .filter(|(c, _)| self.effective_layout(**c).width != Length::Fill)
                .map(|(_, size)| size[0])
                .sum();
            let fills = active
                .iter()
                .filter(|c| self.effective_layout(**c).width == Length::Fill)
                .count();
            if fills > 0 {
                let share = ((inner - fixed - layout.gap * active.len().saturating_sub(1) as f32)
                    / fills as f32)
                    .max(0.0);
                for (position, c) in active.iter().copied().enumerate() {
                    if self.effective_layout(c).width == Length::Fill {
                        sizes[position] = self.measure_node(c, share, text);
                        sizes[position][0] = share;
                    }
                }
            }
        }
        if !sizes.is_empty() {
            intrinsic = match layout.flow {
                Flow::Column => [
                    sizes.iter().map(|s| s[0]).fold(0.0, f32::max),
                    sizes.iter().map(|s| s[1]).sum::<f32>() + layout.gap * (sizes.len() - 1) as f32,
                ],
                Flow::Row => [
                    sizes.iter().map(|s| s[0]).sum::<f32>() + layout.gap * (sizes.len() - 1) as f32,
                    sizes.iter().map(|s| s[1]).fold(0.0, f32::max),
                ],
                Flow::Overlay => [
                    sizes.iter().map(|s| s[0]).fold(0.0, f32::max),
                    sizes.iter().map(|s| s[1]).fold(0.0, f32::max),
                ],
                Flow::Grid { columns } => [
                    inner,
                    sizes
                        .chunks(columns)
                        .map(|row| row.iter().map(|s| s[1]).fold(0.0, f32::max))
                        .sum::<f32>()
                        + layout.gap * (sizes.len().div_ceil(columns) - 1) as f32,
                ],
            };
        }
        if matches!(self.nodes[i].element.widget, Widget::Button(_))
            && self.nodes[i].element.button_variant == Some(ButtonVariant::Icon)
        {
            intrinsic[0] = intrinsic[0].max(36.0);
            intrinsic[1] = intrinsic[1].max(36.0);
        }
        intrinsic[0] += padding.horizontal();
        intrinsic[1] += padding.vertical();
        match layout.width {
            Length::Px(v) => intrinsic[0] = v,
            Length::Percent(_) => intrinsic[0] = available,
            _ => {}
        }
        if let Length::Px(v) = layout.height {
            intrinsic[1] = v;
        }
        intrinsic[0] = clamp_constraints(intrinsic[0], layout.min_width, layout.max_width);
        intrinsic[1] = clamp_constraints(intrinsic[1], layout.min_height, layout.max_height);
        self.nodes[i].natural = [intrinsic[0], intrinsic[1]];
        [
            bounded_extent(intrinsic[0] + layout.margin.horizontal()),
            bounded_extent(intrinsic[1] + layout.margin.vertical()),
        ]
    }
    fn arrange(&mut self, i: usize, mut bounds: Rect, parent_clip: Option<Rect>) {
        let l = self.effective_layout(i);
        bounds.x += l.offset[0];
        bounds.y += l.offset[1];
        self.nodes[i].bounds = bounds;
        self.nodes[i].parent_clip = parent_clip;
        self.nodes[i].clip = parent_clip.and_then(|c| c.intersection(bounds));
        let inner = l.insets().apply(bounds);
        if matches!(self.nodes[i].element.widget, Widget::Paragraph(_)) {
            let clip = self.nodes[i].clip;
            for child in self.nodes[i].children.clone() {
                self.nodes[child].bounds = inner;
                self.nodes[child].parent_clip = clip;
                self.nodes[child].clip = clip.and_then(|c| c.intersection(inner));
            }
            return;
        }
        let children = self.nodes[i].children.clone();
        let active: Vec<_> = children
            .into_iter()
            .filter(|c| {
                self.nodes[*c].element.visible
                    && !matches!(self.nodes[*c].element.widget, Widget::Popup { .. })
            })
            .collect();
        if let Widget::Collection(c) = &self.nodes[i].element.widget {
            let rows = c.visible_items().len().div_ceil(c.columns());
            self.nodes[i].scroll_max = (rows as f32 * super::collection::COLLECTION_ROW_HEIGHT
                + c.header_height()
                - inner.height)
                .max(0.0);
            self.nodes[i].scroll = self.nodes[i].scroll.clamp(0.0, self.nodes[i].scroll_max);
        }
        if active.is_empty() {
            return;
        }
        if let Some(split) = self.nodes[i].element.split_layout
            && active.len() == 3
            && let Widget::Splitter(slider) = self.nodes[active[1]].element.widget
        {
            let horizontal = split.orientation == Orientation::Horizontal;
            let extent = if horizontal {
                inner.width
            } else {
                inner.height
            };
            let divider = 8.0f32.min(extent);
            let available = (extent - divider).max(0.0);
            let min = split.min_pane.min(available / 2.0);
            let fraction = if horizontal {
                slider.fraction()
            } else {
                1.0 - slider.fraction()
            };
            let first = (available * fraction).clamp(min, available - min);
            let sizes = [first, divider, available - first];
            let clip = parent_clip.and_then(|c| c.intersection(inner));
            let mut position = 0.0;
            for (child, size) in active.iter().zip(sizes) {
                let bounds = if horizontal {
                    Rect::new(inner.x + position, inner.y, size, inner.height)
                } else {
                    Rect::new(inner.x, inner.y + position, inner.width, size)
                };
                self.arrange(*child, bounds, clip);
                position += size;
            }
            return;
        }
        let scroll = matches!(self.nodes[i].element.widget, Widget::Scroll);
        let content_h = match l.flow {
            Flow::Column => {
                active
                    .iter()
                    .map(|c| self.outer_at(*c, 1, inner.height))
                    .sum::<f32>()
                    + l.gap * (active.len() - 1) as f32
            }
            Flow::Grid { columns } => {
                active
                    .chunks(columns)
                    .map(|row| {
                        row.iter()
                            .map(|c| self.outer_at(*c, 1, inner.height))
                            .fold(0.0, f32::max)
                    })
                    .sum::<f32>()
                    + l.gap * (active.len().div_ceil(columns) - 1) as f32
            }
            _ => active
                .iter()
                .map(|c| self.outer_at(*c, 1, inner.height))
                .fold(0.0, f32::max),
        };
        self.nodes[i].scroll_max = if scroll {
            (content_h - inner.height).max(0.0)
        } else {
            0.0
        };
        self.nodes[i].scroll = self.nodes[i].scroll.clamp(0.0, self.nodes[i].scroll_max);
        let clip = if scroll || l.clip == ClipMode::Content {
            parent_clip.and_then(|c| c.intersection(inner))
        } else if l.clip == ClipMode::Bounds {
            self.nodes[i].clip
        } else {
            parent_clip
        };
        let horizontal = l.flow == Flow::Row;
        let axis = usize::from(!horizontal);
        let space = if horizontal {
            inner.width
        } else {
            inner.height
        };
        let fixed: f32 = active
            .iter()
            .filter(|c| scroll || dimension(self.effective_layout(**c), axis) != Length::Fill)
            .map(|c| self.outer_at(*c, axis, space))
            .sum();
        let fills = active
            .iter()
            .filter(|c| !scroll && dimension(self.effective_layout(**c), axis) == Length::Fill)
            .count();
        let share = if fills > 0 {
            ((space - fixed - l.gap * (active.len() - 1) as f32) / fills as f32).max(0.0)
        } else {
            0.0
        };
        let (justify_offset, extra_gap) =
            if !scroll && fills == 0 && matches!(l.flow, Flow::Row | Flow::Column) {
                let remaining = (space - fixed - l.gap * (active.len() - 1) as f32).max(0.0);
                match l.justify {
                    Justify::Start => (0.0, 0.0),
                    Justify::Center => (remaining / 2.0, 0.0),
                    Justify::End => (remaining, 0.0),
                    Justify::SpaceBetween => {
                        if active.len() > 1 {
                            (0.0, remaining / (active.len() - 1) as f32)
                        } else {
                            (0.0, 0.0)
                        }
                    }
                }
            } else {
                (0.0, 0.0)
            };
        let mut cursor = if horizontal {
            inner.x + justify_offset
        } else {
            inner.y - self.nodes[i].scroll + justify_offset
        };
        let mut grid_y = inner.y - self.nodes[i].scroll;
        let grid_columns = if let Flow::Grid { columns } = l.flow {
            columns
        } else {
            1
        };
        for (position, c) in active.iter().copied().enumerate() {
            let cl = self.effective_layout(c);
            let node = &self.nodes[c];
            let margin = cl.margin;
            let available_w = (inner.width - margin.horizontal()).max(0.0);
            let available_h = (inner.height - margin.vertical()).max(0.0);
            let mut w = clamp_constraints(
                resolve(cl.width, node.natural[0], available_w),
                cl.min_width,
                cl.max_width,
            );
            let mut h = clamp_constraints(
                resolve(cl.height, node.natural[1], available_h),
                cl.min_height,
                cl.max_height,
            );
            if scroll && matches!(cl.height, Length::Auto | Length::Fill) {
                h = clamp_constraints(node.natural[1], cl.min_height, cl.max_height);
            }
            let r = match l.flow {
                Flow::Overlay => Rect::new(
                    inner.x + margin.left + align(l.align, available_w, w),
                    inner.y + margin.top + align(l.align, available_h, h) - self.nodes[i].scroll,
                    w,
                    h,
                ),
                Flow::Grid { columns } => {
                    let cell =
                        ((inner.width - l.gap * (columns - 1) as f32) / columns as f32).max(0.0);
                    w = clamp_constraints(
                        resolve(
                            cl.width,
                            node.natural[0],
                            (cell - margin.horizontal()).max(0.0),
                        ),
                        cl.min_width,
                        cl.max_width,
                    )
                    .min((cell - margin.horizontal()).max(0.0));
                    if cl.height == Length::Fill {
                        h = clamp_constraints(node.natural[1], cl.min_height, cl.max_height);
                    }
                    let r = Rect::new(
                        inner.x + (position % columns) as f32 * (cell + l.gap) + margin.left,
                        grid_y + margin.top,
                        w,
                        h,
                    );
                    if position % columns == columns - 1 {
                        let start = position + 1 - grid_columns;
                        grid_y += active[start..=position]
                            .iter()
                            .map(|j| self.outer_at(*j, 1, inner.height))
                            .fold(0.0, f32::max)
                            + l.gap;
                    }
                    r
                }
                Flow::Row => {
                    if cl.width == Length::Fill {
                        w = clamp_constraints(
                            (share - margin.horizontal()).max(0.0),
                            cl.min_width,
                            cl.max_width,
                        );
                    }
                    let r = Rect::new(
                        cursor + margin.left,
                        inner.y + margin.top + align(l.align, available_h, h)
                            - self.nodes[i].scroll,
                        w,
                        h,
                    );
                    cursor += w + margin.horizontal() + l.gap + extra_gap;
                    r
                }
                Flow::Column => {
                    if cl.height == Length::Fill {
                        h = clamp_constraints(
                            if scroll {
                                node.natural[1]
                            } else {
                                (share - margin.vertical()).max(0.0)
                            },
                            cl.min_height,
                            cl.max_height,
                        );
                    }
                    let r = Rect::new(
                        inner.x + margin.left + align(l.align, available_w, w),
                        cursor + margin.top,
                        w,
                        h,
                    );
                    cursor += h + margin.vertical() + l.gap + extra_gap;
                    r
                }
            };
            self.arrange(c, r, clip);
        }
    }
    fn outer_at(&self, index: usize, axis: usize, available: f32) -> f32 {
        let layout = self.effective_layout(index);
        let margin = if axis == 0 {
            layout.margin.horizontal()
        } else {
            layout.margin.vertical()
        };
        let (min, max) = if axis == 0 {
            (layout.min_width, layout.max_width)
        } else {
            (layout.min_height, layout.max_height)
        };
        let size = clamp_constraints(
            match dimension(layout, axis) {
                Length::Percent(fraction) => (available - margin).max(0.0) * fraction,
                Length::Px(value) => value,
                Length::Auto | Length::Fill => self.nodes[index].natural[axis],
            },
            min,
            max,
        );
        size + margin
    }
}
fn dimension(layout: Layout, axis: usize) -> Length {
    if axis == 0 {
        layout.width
    } else {
        layout.height
    }
}
fn resolve(length: Length, natural: f32, available: f32) -> f32 {
    bounded_extent(match length {
        Length::Px(v) => v,
        Length::Percent(fraction) => available * fraction,
        Length::Auto => natural.min(available),
        Length::Fill => available,
    })
}
fn clamp_constraints(mut size: f32, min: Option<f32>, max: Option<f32>) -> f32 {
    if let Some(max) = max {
        size = size.min(max);
    }
    if let Some(min) = min {
        size = size.max(min);
    }
    bounded_extent(size)
}
fn bounded_extent(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, MAX_LAYOUT_METRIC)
    } else {
        0.0
    }
}
fn align(a: Align, available: f32, size: f32) -> f32 {
    match a {
        Align::Center => (available - size).max(0.0) / 2.0,
        Align::End => (available - size).max(0.0),
        _ => 0.0,
    }
}

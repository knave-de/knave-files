# Knave UI

[![Crates.io](https://img.shields.io/crates/v/knave-ui.svg)](https://crates.io/crates/knave-ui)
[![Documentation](https://img.shields.io/badge/docs-knave--de.github.io-08a9d8)](https://knave-de.github.io/ui/overview/)
[![docs.rs](https://img.shields.io/docsrs/knave-ui)](https://docs.rs/knave-ui)
[![CI](https://github.com/knave-de/knave-ui/actions/workflows/ci.yml/badge.svg)](https://github.com/knave-de/knave-ui/actions/workflows/ci.yml)
[![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](https://www.rust-lang.org/)
[![License: MIT / OFL-1.1](https://img.shields.io/badge/license-MIT%20%2F%20OFL--1.1-blue.svg)](https://github.com/knave-de/knave-ui/blob/master/LICENSE)

**Reusable Rust UI toolkit, `wgpu` 2D renderer, and standalone window host for [Knave](https://knave-de.github.io/) (`0.0.2`).**

![Knave UI widget gallery](https://raw.githubusercontent.com/knave-de/knave-ui/master/docs/assets/widget-gallery.png)

## Documentation

- **Documentation site:** [knave-de.github.io/ui/overview](https://knave-de.github.io/ui/overview/) — guides for [Getting Started](https://knave-de.github.io/ui/getting-started/), [Application Model](https://knave-de.github.io/ui/application-model/), [Widgets](https://knave-de.github.io/ui/widgets/), [Styling](https://knave-de.github.io/ui/styling/), and the [CSS Reference](https://knave-de.github.io/css/overview/).
- **Rust API docs:** [`knave-ui`](https://docs.rs/knave-ui) · [`knave-renderer`](https://docs.rs/knave-renderer) · [`knave-app`](https://docs.rs/knave-app) on docs.rs.
- **Source repository:** [github.com/knave-de/knave-ui](https://github.com/knave-de/knave-ui) (built for [Knave Desktop](https://github.com/knave-de/knave) and standalone Linux/cross-platform `wgpu` applications).

## Workspace crates

| Crate | Version | API Docs | Role |
| --- | --- | --- | --- |
| [`knave-ui`](https://crates.io/crates/knave-ui) | `0.0.2` | [docs.rs](https://docs.rs/knave-ui) | Renderer-independent geometry, paint styles, ordered `DisplayList`, retained `Scene` toolkit, CSS engine, bundled fonts, and Tabler/SVG icons — with zero GPU, Wayland, or desktop-service dependencies. |
| [`knave-renderer`](https://crates.io/crates/knave-renderer) | `0.0.2` | [docs.rs](https://docs.rs/knave-renderer) | `wgpu` 2D renderer (`WgpuPainter`) and Cosmic Text / Glyphon text engine with SDF rounded shapes, isolated group-opacity compositing, Wayland display-first EGL startup, and CPU software-adapter fallback (`lavapipe`/`llvmpipe`). |
| [`knave-app`](https://crates.io/crates/knave-app) | `0.0.2` | [docs.rs](https://docs.rs/knave-app) | Standalone single-window `winit` + `wgpu` application host with clipboard, IME, live portal/file theme updates, window controls, custom shortcuts, drag-and-drop file events, and background `WakeHandle`s. |

`knave-renderer` and `knave-app` depend on `knave-ui`; `knave-ui` does not depend on `knave-renderer` or `knave-app`.

## Quick start

Add the host and toolkit crates to `Cargo.toml` (requires **Rust 1.88+** and Edition 2024; for headless or custom window hosting, depend on `knave-ui = "0.0.2"` and `knave-renderer = "0.0.2"` directly):

```toml
[dependencies]
knave-app = "0.0.2"
knave-ui = "0.0.2"
```

Create a retained `Scene`, implement `knave_app::Application`, and launch a window:

```rust
use knave_app::{AppContext, AppResult, Application};
use knave_ui::toolkit::{Action, Element, ElementId, Layout, Scene, Widget};

struct Counter {
    scene: Scene,
    count: u32,
}

impl Application for Counter {
    fn scene(&mut self) -> &mut Scene {
        &mut self.scene
    }

    fn action(&mut self, action: Action, _ctx: &mut AppContext<'_>) -> AppResult {
        if action == Action::Activated(ElementId(3)) {
            self.count += 1;
            self.scene
                .set_text(ElementId(2), format!("Count: {}", self.count))?;
        }
        Ok(())
    }
}

fn main() -> AppResult {
    let root = Element::new(1, Widget::Panel)
        .layout(Layout::new().padding(20.0).gap(12.0))
        .children(vec![
            Element::new(2, Widget::Text("Count: 0".into())),
            Element::new(3, Widget::Button("Add one".into())).class("primary"),
        ]);
    let app = Counter {
        scene: Scene::new(root)?,
        count: 0,
    };
    knave_app::run("Counter", [400.0, 240.0], app)
}
```

## Highlights

- **Retained scene & rich widget set:** Flexbox-like `Row`, `Column`, `Grid`, and `Overlay` layout, roving-focus groups, virtualized-paint `List` / `IconGrid` / `Tree` / `Table`, grapheme-aware `TextEdit` (placeholder, undo/redo, Unicode word navigation, multiline scroll), drag-and-drop, modal popups, context menus, command palette, and opt-in `.ellipsize(true)` truncation.
- **Bounded CSS cascade & accessibility profiles:** Five-layer CSS cascade with CSS custom properties (`var(--name, fallback)`), borders, outlines, shadows, isolated group opacity, and eight bundled appearance profiles (`Dark`/`Light` × `Standard`/`HighContrast` × `FullColor`/`Monochrome`).
- **Fonts & icons out of the box:** `knave_ui::fonts` bundles `Poppins`, `Noto Serif`, and `JetBrains Mono` (automatically loaded by `knave-renderer`), `TablerIcon::named` provides 19 curated themed Tabler icons rasterized at device scale, and `UiImage::from_svg` / `UiImage::from_rgba` handle custom artwork.
- **Flexible hosting:** Launch with `knave_app::run` (follows Linux `org.freedesktop.portal.Settings` color-scheme preference), `knave_app::run_unthemed`, `knave_app::run_with_theme_provider`, or `knave_app::run_with_options` (`WindowOptions` for sizing, decorations, Wayland/X11 `app_id`, icons, and themes).

## Widget gallery & examples

Run the interactive widget gallery from a checkout of [knave-ui](https://github.com/knave-de/knave-ui) on any Wayland or X11 desktop:

```sh
cargo run -p knave-app --example widget-gallery --locked
```

- Browse Core, Layout, Navigation, Overlays, States, and Coverage pages; toggle dark/light, contrast, and monochrome profiles live; press `Ctrl+K` (`Cmd+K` on macOS) for the command palette or `Ctrl+Q` (`Cmd+Q`) to close.
- Capture every page and scheme to PPM frames headlessly:
  ```sh
  KNAVE_GALLERY_CAPTURE_DIR=/tmp/knave-gallery cargo test -p knave-app --example widget-gallery --locked capture_pages
  ```
- Try the CSS group-opacity demo:
  ```sh
  cargo run -p knave-app --example opacity-demo --locked
  ```

See the [widget gallery source](https://github.com/knave-de/knave-ui/blob/master/crates/knave-app/examples/widget-gallery.rs) and the [examples guide](https://knave-de.github.io/ui/examples/).

## Current scope & limitations

- **Platform target:** `knave-ui` and `knave-renderer` target Linux first and are portable across `wgpu` platforms. In `knave-app`, live Settings portal theme sync, `inotify` theme-file watching, and Wayland/X11 `app_id` assignment are currently implemented for Linux (`cfg(target_os = "linux")`).
- **Accessibility:** `Scene::accessibility()` exports a renderer-independent semantic tree (`Role`, names, descriptions, bounds, relationships, states) for hosts to adapt; the toolkit does not install an OS accessibility bridge directly.
- **Animations & transitions:** Scene-owned feedback animation (spinners, indeterminate progress bars) and toast expiry timers are supported with bounded wakeups; general CSS property transitions/interpolations are not implemented.
- **API stability (`0.0.x`):** Extensible public enums and structs are marked `#[non_exhaustive]` ahead of `0.1.0`, though `0.0.x` releases may include breaking API refinements as Knave applications stabilize.

## Development & architecture

Run the full local verification suite before opening a pull request:

```sh
python3 scripts/check-dependency-boundary.py
python3 scripts/check-docs-and-metadata.py
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test --workspace --examples --locked
cargo test --doc --workspace --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo build --workspace --release --locked
```

GPU readback tests require a Vulkan adapter (Mesa `lavapipe`/`llvmpipe` software rendering is supported) and system fonts. Set `KNAVE_RENDERER_TEST_FRAME` or `KNAVE_RENDERER_GALLERY_FRAME` to inspect rendered frames.

Contributor architecture notes live in the repository:
[renderer foundation](https://github.com/knave-de/knave-ui/blob/master/docs/architecture/renderer-foundation.md) ·
[scene toolkit](https://github.com/knave-de/knave-ui/blob/master/docs/architecture/scene-toolkit.md) ·
[standalone apps](https://github.com/knave-de/knave-ui/blob/master/docs/architecture/standalone-apps.md) ·
[widget catalog](https://github.com/knave-de/knave-ui/blob/master/docs/architecture/widget-catalog.md) ·
[theme selectors](https://github.com/knave-de/knave-ui/blob/master/docs/architecture/theme-selectors.md) ·
[releasing guide](https://github.com/knave-de/knave-ui/blob/master/docs/releasing.md).

## Licensing

- Library source code (`knave-ui`, `knave-renderer`, `knave-app`) and bundled Tabler icon SVGs (`crates/knave-ui/assets/tabler/`) are licensed under the **MIT License** ([LICENSE](https://github.com/knave-de/knave-ui/blob/master/LICENSE), [Tabler icon license](https://github.com/knave-de/knave-ui/blob/master/crates/knave-ui/assets/tabler/LICENSE)).
- Bundled fonts (`Poppins`, `Noto Serif`, `JetBrains Mono`) are licensed under the **SIL Open Font License 1.1** (`OFL-1.1`; see the accompanying `OFL-*.txt` files in [assets/fonts](https://github.com/knave-de/knave-ui/tree/master/crates/knave-ui/assets/fonts)). Accordingly, `knave-ui` declares `MIT AND OFL-1.1`.

//! Use Knave's full theme inside its session. Other desktops supply portal preferences.
use knave_app::{ThemeProvider, ThemeSelection, WindowOptions};
use knave_config::{AppearanceConfig, ChromaPreference, ConfigDocument};
use knave_ui::toolkit::{Chroma, Contrast, Theme, ThemePolicy, theme_file};
use std::{path::PathBuf, sync::Arc};

struct DesktopTheme;
fn selected(a: &AppearanceConfig) -> Result<(ThemePolicy, PathBuf), String> {
    let scheme = if a.effective_theme().is_light() {
        Theme::Light
    } else {
        Theme::Dark
    };
    let contrast = if a.high_contrast() {
        Contrast::High
    } else {
        Contrast::Standard
    };
    let chroma = match a.chroma {
        ChromaPreference::Monochrome => Chroma::Monochrome,
        ChromaPreference::FullColor => Chroma::FullColor,
    };
    let home = theme_file::data_home().map_err(|e| e.to_string())?;
    let css = theme_file::theme_css_path(home, &a.theme_name, scheme).map_err(|e| e.to_string())?;
    Ok((ThemePolicy::new(scheme, contrast, chroma), css))
}
impl ThemeProvider for DesktopTheme {
    fn load(&self) -> Result<ThemeSelection, String> {
        let doc = ConfigDocument::at_default_path().map_err(|e| e.to_string())?;
        let (policy, path) = selected(&doc.config().appearance)?;
        let css = theme_file::load_css(path)
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        Ok(ThemeSelection::new(policy, css))
    }
    fn watch_paths(&self) -> Vec<PathBuf> {
        let mut paths = ConfigDocument::system_paths();
        if let Ok(path) = ConfigDocument::default_path() {
            paths.push(path)
        }
        if let Ok(doc) = ConfigDocument::at_default_path()
            && let Ok((_, css)) = selected(&doc.config().appearance)
        {
            paths.push(css)
        }
        paths
    }
}
pub fn configure(options: WindowOptions) -> WindowOptions {
    if std::env::var_os("KNAVE_SESSION").as_deref() == Some(std::ffi::OsStr::new("1"))
        || std::env::var("XDG_CURRENT_DESKTOP")
            .is_ok_and(|v| v.split(':').any(|x| x.eq_ignore_ascii_case("knave")))
    {
        options.theme_provider(Arc::new(DesktopTheme))
    } else {
        options
    }
}
#[test]
fn custom_light_monochrome_policy() {
    let appearance = AppearanceConfig {
        theme: knave_config::Theme::Light,
        theme_name: "sample".into(),
        contrast: knave_config::ContrastPreference::High,
        chroma: ChromaPreference::Monochrome,
        ..Default::default()
    };
    let (policy, path) = selected(&appearance).unwrap();
    assert_eq!(
        policy,
        ThemePolicy::new(Theme::Light, Contrast::High, Chroma::Monochrome)
    );
    assert!(path.ends_with("sample/light.css"));
}

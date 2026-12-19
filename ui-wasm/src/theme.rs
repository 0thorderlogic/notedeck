//! Themes: built-in light/dark/system and imported JSON themes (port of `applyTheme` in app.js).
//! `apply_theme` writes CSS variables on `<html>` and feeds the `theme` / `preview_vars`
//! signals that viewers react to.

use std::collections::BTreeMap;

use leptos::prelude::*;
use notedeck_types::Config;
use serde::Deserialize;
use wasm_bindgen::{JsCast, JsValue};

use crate::state::Store;
use crate::util::js_call;

/// `theme::CustomTheme` from the backend (already validated there).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CustomTheme {
    pub id: String,
    pub name: String,
    pub base: String,
    pub colors: BTreeMap<String, String>,
    pub font_ui: Option<String>,
    pub font_mono: Option<String>,
    pub radius: Option<u32>,
}

pub fn custom_themes(cfg: &Config) -> Vec<CustomTheme> {
    cfg.custom_themes.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect()
}

/// The custom theme selected by `value` (`custom:<id>`), if any.
pub fn custom_theme(cfg: &Config, value: &str) -> Option<CustomTheme> {
    let id = value.strip_prefix("custom:")?;
    custom_themes(cfg).into_iter().find(|t| t.id == id)
}

fn css_supports_color(value: &str) -> bool {
    let Some(win) = web_sys::window() else { return false };
    let Ok(css) = js_sys::Reflect::get(&win, &JsValue::from_str("CSS")) else { return false };
    js_call(&css, "supports", &[JsValue::from_str("color"), JsValue::from_str(value)])
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub fn system_is_dark() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
        .is_some_and(|m| m.matches())
}

impl Store {
    /// Apply the configured theme to the document.
    pub fn apply_theme(self) {
        let Some(win) = web_sys::window() else { return };
        let Some(root) = win.document().and_then(|d| d.document_element()).and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        else {
            return;
        };
        let style = root.style();
        for p in self.theme_props.get_value() {
            let _ = style.remove_property(&p);
        }
        let mut props: Vec<String> = Vec::new();
        let cfg = self.config.get_untracked();
        let custom = custom_theme(&cfg, &cfg.theme);
        let pick = match &custom {
            Some(c) => c.base.clone(),
            None if cfg.theme == "light" || cfg.theme == "dark" => cfg.theme.clone(),
            None => if system_is_dark() { "dark".into() } else { "light".into() },
        };
        let resolved = if pick == "dark" { "dark" } else { "light" };
        let _ = root.set_attribute("data-theme", resolved);
        if let Some(c) = &custom {
            // Values were validated by the backend (theme.rs); set_property cannot escape the declaration.
            let mut set = |prop: &str, value: &str| {
                let _ = style.set_property(prop, value);
                props.push(prop.to_string());
            };
            for (prop, value) in &c.colors {
                if prop.starts_with("--") && css_supports_color(value) {
                    set(prop, value);
                }
            }
            if let Some(f) = &c.font_ui {
                set("--sans", &format!("{f}, system-ui, sans-serif"));
            }
            if let Some(f) = &c.font_mono {
                set("--mono", &format!("{f}, ui-monospace, monospace"));
            }
            if let Some(r) = c.radius {
                set("--radius", &format!("{r}px"));
            }
            let cs = win.get_computed_style(&root).ok().flatten();
            let v = |p: &str| cs.as_ref().and_then(|c| c.get_property_value(p).ok()).unwrap_or_default().trim().to_string();
            self.preview_vars.set(Some(serde_json::json!({
                "bg": v("--bg"), "fg": v("--fg"), "muted": v("--fg-muted"),
                "border": v("--border"), "code": v("--bg-sunken"), "link": v("--fg"),
            })));
        } else {
            self.preview_vars.set(None);
        }
        self.theme_props.set_value(props);
        self.theme.set(resolved.to_string());
        let _ = win.dispatch_event(&web_sys::Event::new("nd-theme").unwrap());
    }
}

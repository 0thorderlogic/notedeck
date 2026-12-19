//! Settings modal and custom themes (port of the settings section of `ui/app.js`).

use leptos::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::dialogs::{confirm_box, modal, Btn, Field, ModalSpec};
use crate::state::{Current, Store};
use crate::tauri::{invoke, invoke_unit, NoArgs};
use crate::theme::{custom_theme, custom_themes, CustomTheme};
use crate::util::{esc, toast};
use notedeck_types::Config;

#[derive(Deserialize)]
struct EngineInfo {
    name: String,
    available: bool,
}

enum SettingsNext {
    Done,
    Again,
}

impl Store {
    pub async fn open_settings(self) {
        while let SettingsNext::Again = self.settings_once().await {}
    }

    async fn settings_once(self) -> SettingsNext {
        let engines = invoke::<_, Vec<EngineInfo>>("latex_engines", &NoArgs {}).await.unwrap_or_default();
        let engine_label = |name: &str, label: &str| {
            let missing = engines.iter().any(|e| e.name == name && !e.available);
            format!("{label}{}", if missing { " \u{2014} not installed" } else { "" })
        };
        let cfg = self.config.get_untracked();
        let libs = cfg
            .roots
            .iter()
            .map(|r| format!("<b>{}</b> <span class=\"muted\">{}</span>", esc(&r.name), esc(&r.path)))
            .collect::<Vec<_>>()
            .join("<br>");
        let mut spec = ModalSpec::new("Settings");
        spec.message = format!(
            "Libraries: {}<br><span class=\"muted small\">Right-click a library in the sidebar to rename or remove it.</span><br><span class=\"muted small\">Themes: import a JSON file with <code>name</code>, <code>base</code>, <code>colors</code>, <code>fonts</code> and <code>radius</code>. Examples are in the <code>themes</code> folder of the source.</span>",
            if libs.is_empty() { "none".to_string() } else { libs }
        );
        let mut themes = vec![
            ("system".to_string(), "Follow system".to_string()),
            ("light".to_string(), "Light".to_string()),
            ("dark".to_string(), "Dark".to_string()),
        ];
        for t in custom_themes(&cfg) {
            themes.push((format!("custom:{}", t.id), format!("{} (custom, {})", t.name, t.base)));
        }
        let fonts = [12, 13, 14, 15, 16, 18, 20, 22].iter().map(|n| (n.to_string(), format!("{n} px"))).collect();
        spec.fields = vec![
            Field::select("theme", "Theme", &cfg.theme, themes),
            Field::select("font", "Editor font size", &cfg.font_size.to_string(), fonts),
            Field::select(
                "defaultMode",
                "Default editor mode",
                if cfg.default_editor_mode.is_empty() { "view" } else { &cfg.default_editor_mode },
                vec![("view".into(), "View (preview)".into()), ("edit".into(), "Edit".into())],
            ),
            Field::checkbox("autosave", "Autosave changes after 1.5s", cfg.autosave),
            Field::select(
                "latexEngine",
                "LaTeX engine",
                if cfg.latex_engine.is_empty() { "auto" } else { &cfg.latex_engine },
                vec![
                    ("auto".into(), "Automatic (Tectonic if bundled, else installed TeX)".into()),
                    ("tectonic".into(), engine_label("tectonic", "Tectonic (bundled)")),
                    ("pdflatex".into(), engine_label("pdflatex", "pdflatex (installed TeX)")),
                    ("xelatex".into(), engine_label("xelatex", "xelatex (installed TeX)")),
                    ("lualatex".into(), engine_label("lualatex", "lualatex (installed TeX)")),
                ],
            ),
        ];
        let mut buttons = vec![Btn { label: "Import theme\u{2026}".into(), value: Some("import".into()), start: true, ..Default::default() }];
        if custom_theme(&cfg, &cfg.theme).is_some() {
            buttons.push(Btn { label: "Remove theme".into(), value: Some("remove".into()), start: true, ..Default::default() });
        }
        buttons.push(Btn::cancel());
        buttons.push(Btn::primary("Save", "ok"));
        spec.buttons = buttons;
        let Some(r) = modal(spec).await else { return SettingsNext::Done };
        match r.button.as_str() {
            "import" => return self.import_theme().await,
            "remove" => return self.remove_theme().await,
            _ => {}
        }
        let new_theme = r.text("theme");
        let new_font: u32 = r.text("font").parse().unwrap_or(cfg.font_size);
        let new_mode = r.text("defaultMode");
        let new_autosave = r.flag("autosave");
        let new_engine = r.text("latexEngine");
        let old_engine = if cfg.latex_engine.is_empty() { "auto".to_string() } else { cfg.latex_engine.clone() };
        let engine_changed = new_engine != old_engine;
        let _ = invoke_unit(
            "set_settings",
            &json!({"theme": new_theme, "fontSize": new_font, "defaultEditorMode": new_mode, "autosave": new_autosave, "latexEngine": new_engine}),
        )
        .await;
        self.config.update(|c| {
            c.theme = new_theme.clone();
            c.font_size = new_font;
            c.default_editor_mode = new_mode.clone();
            c.autosave = new_autosave;
            c.latex_engine = new_engine.clone();
        });
        let latex_open = matches!(self.current.get_untracked(), Some(Current::Entry { ref kind, .. }) if kind == "latex");
        if engine_changed && latex_open && !self.dirty.get_untracked() {
            self.rerender_view();
        }
        self.apply_chrome_vars();
        self.apply_theme();
        SettingsNext::Done
    }

    pub async fn select_theme(self, value: &str) {
        let _ = invoke_unit("set_settings", &json!({"theme": value})).await;
        self.config.update(|c| c.theme = value.to_string());
        self.apply_theme();
    }

    async fn import_theme(self) -> SettingsNext {
        match invoke::<_, Option<CustomTheme>>("import_theme", &NoArgs {}).await {
            Ok(Some(t)) => {
                if let Ok(cfg) = invoke::<_, Config>("get_config", &NoArgs {}).await {
                    self.config.set(cfg);
                }
                self.select_theme(&format!("custom:{}", t.id)).await;
                toast(format!("Theme \"{}\" imported", t.name), "info");
            }
            Ok(None) => {}
            Err(e) => toast(e, "error"),
        }
        SettingsNext::Again
    }

    async fn remove_theme(self) -> SettingsNext {
        let cfg = self.config.get_untracked();
        if let Some(t) = custom_theme(&cfg, &cfg.theme) {
            let msg = format!("Remove the custom theme \"{}\"? The JSON file itself is not touched.", t.name);
            if confirm_box("Remove theme", &msg, "Remove", true).await {
                let _ = invoke_unit("remove_theme", &json!({"id": t.id})).await;
                if let Ok(cfg) = invoke::<_, Config>("get_config", &NoArgs {}).await {
                    self.config.set(cfg);
                }
                self.apply_theme();
            }
        }
        SettingsNext::Again
    }
}

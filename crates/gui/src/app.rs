//! The application shell: navigation rail, pages, snackbars, dialogs and keyboard shortcuts.

use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Action, AnyElement, App, Context, Entity, FocusHandle, KeyBinding, SharedString, WeakEntity,
    Window, actions, div, px,
};
use lyricbridge_core::i18n::t;

use crate::md::*;
use crate::pages::batch::BatchPage;
use crate::pages::convert::ConvertPage;
use crate::pages::local::LocalPage;
use crate::pages::search::SearchPage;
use crate::pages::settings::{Section, SettingsPage};
use crate::runtime::engine;
use crate::state::{Library, LoginModel};

actions!(
    lyricbridge,
    [
        FocusSearch,
        Save,
        ToggleEdit,
        CopyLyrics,
        GotoSearch,
        GotoBatch,
        GotoConvert,
        GotoLocal,
        OpenSettings,
        ShowShortcuts,
        DismissOverlay,
    ]
);

pub fn bind_keys(cx: &mut App) {
    let m = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    let k = |key: &str| -> &'static str { Box::leak(format!("{m}-{key}").into_boxed_str()) };
    cx.bind_keys([
        KeyBinding::new(k("f"), FocusSearch, Some("AppRoot")),
        KeyBinding::new(k("s"), Save, Some("SearchPage")),
        KeyBinding::new(k("e"), ToggleEdit, Some("SearchPage")),
        KeyBinding::new(k("shift-c"), CopyLyrics, Some("SearchPage")),
        KeyBinding::new(k("1"), GotoSearch, Some("AppRoot")),
        KeyBinding::new(k("2"), GotoBatch, Some("AppRoot")),
        KeyBinding::new(k("3"), GotoConvert, Some("AppRoot")),
        KeyBinding::new(k("4"), GotoLocal, Some("AppRoot")),
        KeyBinding::new(k(","), OpenSettings, Some("AppRoot")),
        KeyBinding::new(k("/"), ShowShortcuts, Some("AppRoot")),
        KeyBinding::new("escape", DismissOverlay, Some("Overlay")),
    ]);
}

/// The shortcut table shown in Settings › Shortcuts: (group key, action key, keys).
pub fn shortcut_table() -> Vec<(&'static str, &'static str, &'static str)> {
    let m = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    };
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    vec![
        ("Shortcuts.Group.Search", "Shortcuts.FuzzySearch", "Enter"),
        (
            "Shortcuts.Group.Search",
            "Shortcuts.ExactSearch",
            leak(format!("{m}Enter")),
        ),
        (
            "Shortcuts.Group.Search",
            "Shortcuts.Save",
            leak(format!("{m}S")),
        ),
        (
            "Shortcuts.Group.Search",
            "Shortcuts.EditLyrics",
            leak(format!("{m}E")),
        ),
        (
            "Shortcuts.Group.Editor",
            "Shortcuts.FindInLyrics",
            leak(format!("{m}F")),
        ),
        (
            "Shortcuts.Group.Editor",
            "Shortcuts.Undo",
            leak(format!("{m}Z")),
        ),
        (
            "Shortcuts.Group.Global",
            "Shortcuts.FocusSearch",
            leak(format!("{m}F")),
        ),
        (
            "Shortcuts.Group.Global",
            "Shortcuts.GoSearch",
            leak(format!("{m}1")),
        ),
        (
            "Shortcuts.Group.Global",
            "Shortcuts.GoBatch",
            leak(format!("{m}2")),
        ),
        (
            "Shortcuts.Group.Global",
            "Shortcuts.GoConvert",
            leak(format!("{m}3")),
        ),
        (
            "Shortcuts.Group.Global",
            "Shortcuts.GoLocal",
            leak(format!("{m}4")),
        ),
        (
            "Shortcuts.Group.Global",
            "Shortcuts.OpenSettings",
            leak(format!("{m},")),
        ),
        (
            "Shortcuts.Group.Global",
            "Shortcuts.ShowShortcuts",
            leak(format!("{m}/")),
        ),
    ]
}

/// A callback run with the window (dialog and snackbar actions).
pub type WindowCallback = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Search,
    Batch,
    Convert,
    Local,
    Settings(Section),
}

struct Snack {
    id: u64,
    text: SharedString,
    tone: Tone,
    action: Option<(SharedString, WindowCallback)>,
}

pub struct DialogSpec {
    pub title: SharedString,
    pub body: SharedString,
    pub confirm: SharedString,
    pub danger: bool,
    pub on_confirm: WindowCallback,
}

/// Handle pages use to talk to the shell.
#[derive(Clone)]
pub struct Shell(pub WeakEntity<AppRoot>);

impl Shell {
    pub fn toast(&self, text: impl Into<SharedString>, tone: Tone, cx: &mut App) {
        let text = text.into();
        self.0
            .update(cx, |root, cx| root.push_snack(text, tone, None, cx))
            .ok();
    }

    pub fn error(&self, text: impl Into<SharedString>, cx: &mut App) {
        self.toast(text, Tone::Error, cx);
    }

    pub fn info(&self, text: impl Into<SharedString>, cx: &mut App) {
        self.toast(text, Tone::Neutral, cx);
    }

    pub fn toast_action(
        &self,
        text: impl Into<SharedString>,
        tone: Tone,
        label: impl Into<SharedString>,
        f: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut App,
    ) {
        let (text, label) = (text.into(), label.into());
        self.0
            .update(cx, |root, cx| {
                root.push_snack(text, tone, Some((label, Rc::new(f))), cx)
            })
            .ok();
    }

    /// Shows an error; a "needs login" error gets a "set cookie" action and re-checks the cookie.
    pub fn report(
        &self,
        e: &lyricbridge_core::Error,
        provider: Option<lyricbridge_core::provider::ProviderId>,
        cx: &mut App,
    ) {
        let msg = lyricbridge_core::i18n::error_message(e);
        if matches!(e, lyricbridge_core::Error::NeedLogin) {
            let shell = self.clone();
            let p = provider.clone();
            self.toast_action(
                msg,
                Tone::Error,
                t("Login.OpenSettings"),
                move |w, cx| shell.open_cookie_settings(p.clone(), w, cx),
                cx,
            );
            if let Some(p) = provider {
                self.0
                    .update(cx, |root, cx| root.login.update(cx, |l, cx| l.check(p, cx)))
                    .ok();
            }
        } else {
            self.error(msg, cx);
        }
    }

    pub fn goto(&self, page: Page, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |root, cx| root.goto(page, window, cx))
            .ok();
    }

    pub fn open_cookie_settings(
        &self,
        provider: Option<lyricbridge_core::provider::ProviderId>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0
            .update(cx, |root, cx| {
                root.goto(Page::Settings(Section::Extensions), window, cx);
                if let (Some(p), Some(s)) = (provider, root.settings.as_ref()) {
                    s.update(cx, |s, cx| s.focus_cookie(&p, window, cx));
                }
            })
            .ok();
    }

    pub fn confirm(&self, spec: DialogSpec, cx: &mut App) {
        self.0
            .update(cx, |root, cx| {
                root.dialog = Some(spec);
                cx.notify();
            })
            .ok();
    }

    pub fn show_song(
        &self,
        item: lyricbridge_core::engine::SongItem,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0
            .update(cx, |root, cx| {
                root.goto(Page::Search, window, cx);
                root.search
                    .update(cx, |s, cx| s.show_item(item, window, cx));
            })
            .ok();
    }

    /// Called after settings changed: re-applies theme and language and refreshes the pages.
    pub fn settings_changed(&self, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |root, cx| root.apply_settings(window, cx))
            .ok();
    }
}

pub struct AppRoot {
    page: Page,
    pub search: Entity<SearchPage>,
    batch: Entity<BatchPage>,
    convert: Option<Entity<ConvertPage>>,
    local: Option<Entity<LocalPage>>,
    pub settings: Option<Entity<SettingsPage>>,
    pub library: Entity<Library>,
    pub login: Entity<LoginModel>,
    snacks: Vec<Snack>,
    next_snack: u64,
    pub dialog: Option<DialogSpec>,
    rail_expanded: bool,
    settings_expanded: bool,
    allow_close: bool,
    focus: FocusHandle,
}

impl AppRoot {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let shell = Shell(cx.entity().downgrade());
        let library = cx.new(|_| Library::default());
        let login = cx.new(|_| LoginModel::default());
        let search =
            cx.new(|cx| SearchPage::new(shell.clone(), library.clone(), login.clone(), window, cx));
        let batch = cx.new(|cx| BatchPage::new(shell.clone(), library.clone(), window, cx));
        cx.observe(&library, |_, _, cx| cx.notify()).detach();
        cx.observe(&login, |_, _, cx| cx.notify()).detach();

        // Follow the system appearance when the theme says so.
        cx.observe_window_appearance(window, |this, window, cx| {
            if engine(cx).settings().general.theme == lyricbridge_core::model::ThemeMode::System {
                this.apply_settings(window, cx);
            }
        })
        .detach();

        // Startup: check cookies, restore the download manager, check for updates.
        login.update(cx, |l, cx| l.check_all(cx));
        {
            let library = library.clone();
            let eng = engine(cx);
            cx.spawn(async move |_, cx| {
                let items = crate::runtime::io(async move { eng.load_recent() }).await;
                library.update(cx, |l, cx| l.restore(items, cx));
            })
            .detach();
        }
        if engine(cx).settings().general.auto_check_update && lyricbridge_core::update::is_enabled()
        {
            let eng = engine(cx);
            let shell = shell.clone();
            cx.spawn(async move |_, cx| {
                let http = eng.http();
                if let Ok(Some(rel)) =
                    crate::runtime::io(async move { lyricbridge_core::update::check(&http).await })
                        .await
                {
                    let url = rel.url.clone();
                    cx.update(|cx| {
                        shell.toast_action(
                            format!("{} {}", t("Update.NewVersion"), rel.version),
                            Tone::Info,
                            t("Dialog.ReleaseNotes.Open"),
                            move |_, cx| cx.open_url(&url),
                            cx,
                        )
                    });
                }
            })
            .detach();
        }

        let root = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            root.update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true)
        });

        Self {
            page: Page::Search,
            search,
            batch,
            convert: None,
            local: None,
            settings: None,
            library,
            login,
            snacks: Vec::new(),
            next_snack: 0,
            dialog: None,
            rail_expanded: window.viewport_size().width > px(1280.),
            settings_expanded: false,
            allow_close: false,
            focus: cx.focus_handle(),
        }
    }

    fn should_close(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.allow_close {
            return true;
        }
        let edited = self.search.read(cx).has_unsaved_edits();
        let confirm = engine(cx).settings().general.confirm_before_exit;
        if !edited && !confirm {
            return self.finish_close(cx);
        }
        let root = cx.entity().downgrade();
        self.dialog = Some(DialogSpec {
            title: t("Dialog.Exit.Title").into(),
            body: if edited {
                t("Editor.ExitWithEdits")
            } else {
                t("Dialog.Exit.Confirm")
            }
            .into(),
            confirm: t("Dialog.Exit.Action").into(),
            danger: edited,
            on_confirm: Rc::new(move |window, cx| {
                root.update(cx, |this, cx| {
                    this.allow_close = true;
                    this.finish_close(cx);
                })
                .ok();
                window.remove_window();
            }),
        });
        cx.notify();
        false
    }

    fn finish_close(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(local) = &self.local {
            local.update(cx, |l, _| l.cancel());
        }
        if let Err(e) = engine(cx).save_settings() {
            tracing::warn!("saving settings failed: {e}");
        }
        cx.quit();
        true
    }

    pub fn push_snack(
        &mut self,
        text: SharedString,
        tone: Tone,
        action: Option<(SharedString, WindowCallback)>,
        cx: &mut Context<Self>,
    ) {
        self.next_snack += 1;
        let id = self.next_snack;
        let secs = if action.is_some() { 8 } else { 4 };
        self.snacks.push(Snack {
            id,
            text,
            tone,
            action,
        });
        if self.snacks.len() > 3 {
            self.snacks.remove(0);
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(secs))
                .await;
            this.update(cx, |this, cx| {
                this.snacks.retain(|s| s.id != id);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn goto(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let leaving_settings =
            matches!(self.page, Page::Settings(_)) && !matches!(page, Page::Settings(_));
        if leaving_settings {
            if let Some(s) = &self.settings {
                s.update(cx, |s, cx| s.commit(window, cx));
            }
            self.apply_settings(window, cx);
        }
        let shell = Shell(cx.entity().downgrade());
        match page {
            Page::Convert if self.convert.is_none() => {
                self.convert = Some(cx.new(|cx| ConvertPage::new(shell, window, cx)))
            }
            Page::Local if self.local.is_none() => {
                self.local = Some(cx.new(|cx| LocalPage::new(shell, window, cx)))
            }
            Page::Settings(section) => {
                if !matches!(self.page, Page::Settings(_)) || self.settings.is_none() {
                    let login = self.login.clone();
                    self.settings = Some(cx.new(|cx| SettingsPage::new(shell, login, window, cx)));
                }
                if let Some(s) = &self.settings {
                    s.update(cx, |s, cx| s.set_section(section, cx));
                }
                self.settings_expanded = true;
            }
            _ => {}
        }
        self.page = page;
        if page == Page::Search {
            self.search
                .update(cx, |s, cx| s.refresh_preview(window, cx));
        }
        cx.notify();
    }

    /// Re-applies theme and language from the settings.
    pub fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = engine(cx).settings();
        lyricbridge_core::i18n::set_language(&s.general.language);
        let dark = match s.general.theme {
            lyricbridge_core::model::ThemeMode::Dark => true,
            lyricbridge_core::model::ThemeMode::Light => false,
            lyricbridge_core::model::ThemeMode::System => {
                matches!(
                    window.appearance(),
                    gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
                )
            }
        };
        MdTheme::new(&s.general.seed_color, dark).install(cx);
        self.search
            .update(cx, |p, cx| p.on_theme_changed(window, cx));
        if let Some(c) = &self.convert {
            c.update(cx, |p, cx| p.on_theme_changed(window, cx));
        }
        window.refresh();
        cx.notify();
    }

    fn nav_item(
        &self,
        id: &'static str,
        icon: &'static str,
        label: String,
        page: Page,
        badge: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = md(cx).c;
        let selected = match (self.page, page) {
            (Page::Settings(_), Page::Settings(_)) => true,
            (a, b) => a == b,
        };
        let expanded = self.rail_expanded;
        let icon_name = if selected {
            format!("{icon}_fill")
        } else {
            icon.to_owned()
        };
        let fg = if selected {
            c.on_secondary_container
        } else {
            c.on_surface_variant
        };
        let indicator = div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .h(px(32.))
            .w(px(56.))
            .rounded_full()
            .when(selected, |d| d.bg(c.secondary_container))
            .child(Icon::new(icon_name).size(px(24.)).color(fg))
            .when_some(badge.filter(|n| *n > 0), |d, n| {
                d.child(
                    div()
                        .absolute()
                        .top(px(-2.))
                        .right(px(6.))
                        .child(count_badge(n, cx)),
                )
            });
        let el = if expanded {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(56.))
                .px(px(16.))
                .mx(px(12.))
                .rounded_full()
                .when(selected, |d| d.bg(c.secondary_container))
                .child(
                    Icon::new(if selected {
                        format!("{icon}_fill")
                    } else {
                        icon.to_owned()
                    })
                    .size(px(24.))
                    .color(fg),
                )
                .child(
                    div()
                        .flex_1()
                        .typo(Type::LabelLarge)
                        .text_color(if selected {
                            c.on_secondary_container
                        } else {
                            c.on_surface_variant
                        })
                        .child(label),
                )
                .when_some(badge.filter(|n| *n > 0), |d, n| {
                    d.child(
                        div()
                            .typo(Type::LabelLarge)
                            .text_color(c.on_surface_variant)
                            .child(n.to_string()),
                    )
                })
                .hover(move |s| {
                    s.bg(if selected {
                        blend(c.secondary_container, c.on_secondary_container, 0.08)
                    } else {
                        c.on_surface.opacity(0.08)
                    })
                })
        } else {
            div()
                .id(id)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .py(px(6.))
                .w(px(80.))
                .child(indicator)
                .child(
                    div()
                        .typo(Type::LabelMedium)
                        .text_color(if selected {
                            c.on_surface
                        } else {
                            c.on_surface_variant
                        })
                        .whitespace_nowrap()
                        .child(label),
                )
        };
        el.cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                let page = match page {
                    Page::Settings(_) => match this.page {
                        Page::Settings(s) => Page::Settings(s),
                        _ => Page::Settings(Section::Lyrics),
                    },
                    p => p,
                };
                this.goto(page, window, cx);
            }))
            .into_any_element()
    }

    fn settings_sub_item(&self, section: Section, cx: &mut Context<Self>) -> AnyElement {
        let c = md(cx).c;
        let selected = self.page == Page::Settings(section);
        div()
            .id(SharedString::from(format!("nav-settings-{section:?}")))
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(40.))
            .pl(px(52.))
            .pr(px(16.))
            .mx(px(12.))
            .rounded_full()
            .when(selected, |d| d.bg(c.secondary_container))
            .typo(Type::LabelLarge)
            .text_color(if selected {
                c.on_secondary_container
            } else {
                c.on_surface_variant
            })
            .child(t(section.label_key()))
            .cursor_pointer()
            .hover(move |s| s.bg(c.on_surface.opacity(0.08)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.goto(Page::Settings(section), window, cx)
            }))
            .into_any_element()
    }

    fn render_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        let count = self.library.read(cx).rows.len();
        let expanded = self.rail_expanded;
        let in_settings = matches!(self.page, Page::Settings(_));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .h_full()
            .w(if expanded { px(280.) } else { px(80.) })
            .bg(c.surface_container)
            .pt(px(12.))
            .pb(px(12.))
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .when(!expanded, |d| d.justify_center())
                    .when(expanded, |d| d.px(px(16.)).gap(px(8.)))
                    .h(px(56.))
                    .child(
                        IconButton::new("rail-toggle", if expanded { "menu_open" } else { "menu" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.rail_expanded = !this.rail_expanded;
                                cx.notify();
                            })),
                    )
                    .when(expanded, |d| {
                        d.child(
                            div()
                                .typo(Type::TitleMedium)
                                .text_color(c.on_surface)
                                .child("LyricBridge"),
                        )
                    }),
            )
            .child(div().h(px(8.)))
            .child(self.nav_item(
                "nav-search",
                "cloud_download",
                t("Nav.Search"),
                Page::Search,
                None,
                cx,
            ))
            .child(self.nav_item(
                "nav-batch",
                "download",
                t("Nav.Batch"),
                Page::Batch,
                Some(count),
                cx,
            ))
            .child(self.nav_item(
                "nav-convert",
                "swap_horiz",
                t("Nav.Convert"),
                Page::Convert,
                None,
                cx,
            ))
            .child(self.nav_item(
                "nav-local",
                "folder_open",
                t("Nav.Local"),
                Page::Local,
                None,
                cx,
            ))
            .child(self.nav_item(
                "nav-settings",
                "settings",
                t("Nav.Settings"),
                Page::Settings(Section::Lyrics),
                None,
                cx,
            ))
            .when(expanded && (in_settings || self.settings_expanded), |d| {
                d.children(Section::ALL.iter().map(|s| self.settings_sub_item(*s, cx)))
            })
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .when(expanded, |d| d.px(px(16.)).gap(px(4.)))
                    .when(!expanded, |d| d.flex_col().items_center().gap(px(4.)))
                    .child(
                        IconButton::new("help-home", "home")
                            .tooltip(t("UI.ProjectHome"))
                            .on_click(|_, _, cx| cx.open_url(env!("CARGO_PKG_REPOSITORY"))),
                    )
                    .child(
                        IconButton::new("help-issue", "bug_report")
                            .tooltip(t("UI.Feedback"))
                            .on_click(|_, _, cx| {
                                cx.open_url(&format!("{}/issues", env!("CARGO_PKG_REPOSITORY")))
                            }),
                    ),
            )
    }

    fn render_snacks(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        div()
            .absolute()
            .bottom(px(24.))
            .left_0()
            .right_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .children(self.snacks.iter().map(|s| {
                let id = s.id;
                let icon = match s.tone {
                    Tone::Error => Some("error"),
                    Tone::Success => Some("check_circle"),
                    Tone::Warning => Some("warning"),
                    _ => None,
                };
                div()
                    .id(("snack", id))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .min_w(px(320.))
                    .max_w(px(640.))
                    .min_h(px(48.))
                    .pl(px(16.))
                    .pr(px(8.))
                    .py(px(6.))
                    .rounded(shape::XS)
                    .bg(c.inverse_surface)
                    .text_color(c.inverse_on_surface)
                    .shadow_lg()
                    .when_some(icon, |d, i| {
                        let col = if s.tone == Tone::Error {
                            c.error_container
                        } else {
                            c.inverse_primary
                        };
                        d.child(Icon::new(i).size(px(20.)).color(col))
                    })
                    .child(div().flex_1().typo(Type::BodyMedium).child(s.text.clone()))
                    .when_some(s.action.clone(), |d, (label, f)| {
                        d.child(
                            div()
                                .id(("snack-action", id))
                                .px(px(12.))
                                .h(px(36.))
                                .flex()
                                .items_center()
                                .rounded_full()
                                .typo(Type::LabelLarge)
                                .text_color(c.inverse_primary)
                                .cursor_pointer()
                                .hover(move |s| s.bg(c.inverse_primary.opacity(0.08)))
                                .child(label)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    f(window, cx);
                                    this.snacks.retain(|s| s.id != id);
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        div()
                            .id(("snack-close", id))
                            .size(px(32.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .cursor_pointer()
                            .hover(move |s| s.bg(c.inverse_on_surface.opacity(0.08)))
                            .child(Icon::new("close").size(px(18.)).color(c.inverse_on_surface))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.snacks.retain(|s| s.id != id);
                                cx.notify();
                            })),
                    )
            }))
    }

    fn render_dialog(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let spec = self.dialog.as_ref()?;
        let c = md(cx).c;
        let on_confirm = spec.on_confirm.clone();
        Some(
            div()
                .id("dialog-scrim")
                .key_context("Overlay")
                .absolute()
                .inset_0()
                .bg(c.scrim.opacity(0.32))
                .flex()
                .items_center()
                .justify_center()
                .on_action(cx.listener(|this, _: &DismissOverlay, _, cx| {
                    this.dialog = None;
                    cx.notify();
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.dialog = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("dialog")
                        .w(px(400.))
                        .max_w(px(560.))
                        .p(px(24.))
                        .rounded(shape::XL)
                        .bg(c.surface_container_high)
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .when(spec.danger, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .justify_center()
                                    .child(Icon::new("warning").size(px(24.)).color(c.error)),
                            )
                        })
                        .child(
                            div()
                                .typo(Type::HeadlineSmall)
                                .text_color(c.on_surface)
                                .child(spec.title.clone()),
                        )
                        .child(
                            div()
                                .typo(Type::BodyMedium)
                                .text_color(c.on_surface_variant)
                                .child(spec.body.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .pt(px(8.))
                                .child(
                                    Button::new("dialog-cancel", t("Dialog.Action.Cancel"))
                                        .text()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.dialog = None;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("dialog-confirm", spec.confirm.clone())
                                        .kind(if spec.danger {
                                            ButtonKind::Danger
                                        } else {
                                            ButtonKind::Text
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dialog = None;
                                            cx.notify();
                                            on_confirm(window, cx);
                                        })),
                                ),
                        ),
                ),
        )
    }

    fn on_goto<A: Action>(page: Page) -> impl Fn(&mut Self, &A, &mut Window, &mut Context<Self>) {
        move |this, _, window, cx| this.goto(page, window, cx)
    }
}

impl Render for AppRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        let page: AnyElement = match self.page {
            Page::Search => self.search.clone().into_any_element(),
            Page::Batch => self.batch.clone().into_any_element(),
            Page::Convert => self
                .convert
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            Page::Local => self
                .local
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            Page::Settings(_) => self
                .settings
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
        };
        let _ = window;
        div()
            .id("app-root")
            .key_context("AppRoot")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .bg(c.surface_container)
            .text_color(c.on_surface)
            .on_action(cx.listener(Self::on_goto::<GotoSearch>(Page::Search)))
            .on_action(cx.listener(Self::on_goto::<GotoBatch>(Page::Batch)))
            .on_action(cx.listener(Self::on_goto::<GotoConvert>(Page::Convert)))
            .on_action(cx.listener(Self::on_goto::<GotoLocal>(Page::Local)))
            .on_action(cx.listener(Self::on_goto::<OpenSettings>(Page::Settings(
                Section::Lyrics,
            ))))
            .on_action(cx.listener(Self::on_goto::<ShowShortcuts>(Page::Settings(
                Section::Shortcuts,
            ))))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.goto(Page::Search, window, cx);
                this.search.update(cx, |s, cx| s.focus_search(window, cx));
            }))
            .child(self.render_rail(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .py(px(8.))
                    .pr(px(8.))
                    .child(
                        div()
                            .size_full()
                            .rounded(shape::L)
                            .bg(c.surface)
                            .overflow_hidden()
                            .child(page),
                    ),
            )
            .child(self.render_snacks(cx))
            .children(self.render_dialog(cx))
    }
}

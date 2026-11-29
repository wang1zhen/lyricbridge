//! Settings, one section at a time (picked in the navigation drawer). Changes apply and save immediately.

use std::collections::HashMap;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, ScrollHandle, SharedString, Subscription, Window, div, px,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::select::{Select, SelectEvent};
use lyricbridge_core::i18n::{LANGUAGES, t, tf};
use lyricbridge_core::lyric::Timestamp;
use lyricbridge_core::lyric::format as tsfmt;
use lyricbridge_core::model::*;
use lyricbridge_core::provider::{AuthKind, CRED_COOKIE, LoginStatus, ProviderId};
use lyricbridge_core::settings::Settings;

use crate::app::{Shell, shortcut_table};
use crate::md::*;
use crate::pages::page_header;
use crate::runtime::{engine, io};
use crate::state::LoginModel;
use crate::widgets::{self, Choice, choice, choice_index, provider_name, short_path};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Lyrics,
    Extensions,
    Network,
    Download,
    Application,
    Shortcuts,
}

impl Section {
    pub const ALL: &'static [Section] = &[
        Section::Lyrics,
        Section::Extensions,
        Section::Network,
        Section::Download,
        Section::Application,
        Section::Shortcuts,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            Section::Lyrics => "UI.LyricCustomization",
            Section::Extensions => "UI.Extensions",
            Section::Network => "UI.Network",
            Section::Download => "UI.DownloadCache",
            Section::Application => "UI.Application",
            Section::Shortcuts => "UI.Shortcuts",
        }
    }
}

/// Which setting a text field edits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Field {
    MatchTolerance,
    MergeSeparator,
    LrcFormat,
    SrtFormat,
    BaiduId,
    BaiduSecret,
    CaiyunToken,
    ProxyHost,
    ProxyPort,
    ProxyUser,
    ProxyPassword,
    Timeout,
    FileTemplate,
    SingerSeparator,
    SingerLimit,
    ConflictSuffix,
    CacheSize,
    StartupLoad,
    SeedColor,
}

/// A select bound to an option enum.
struct EnumSelect {
    state: Entity<Choice>,
    labels: Vec<SharedString>,
}

pub struct SettingsPage {
    shell: Shell,
    login: Entity<LoginModel>,
    section: Section,
    inputs: HashMap<Field, Entity<InputState>>,
    cookies: Vec<(ProviderId, Entity<InputState>)>,
    selects: HashMap<&'static str, EnumSelect>,
    lrc_preset: Entity<Choice>,
    srt_preset: Entity<Choice>,
    kinds: Vec<(LyricKind, bool)>,
    errors: HashMap<Field, String>,
    notice: Option<(String, Tone)>,
    cookie_rev: HashMap<ProviderId, u64>,
    scroll: ScrollHandle,
    _subs: Vec<Subscription>,
}

fn kinds_order(selected: &[LyricKind]) -> Vec<(LyricKind, bool)> {
    let mut v: Vec<(LyricKind, bool)> = selected.iter().map(|k| (*k, true)).collect();
    v.extend(
        LyricKind::ALL
            .iter()
            .filter(|k| !selected.contains(k))
            .map(|k| (*k, false)),
    );
    v
}

fn preset_labels(presets: &[&str]) -> Vec<SharedString> {
    presets
        .iter()
        .map(|p| SharedString::from(*p))
        .chain(std::iter::once(SharedString::from(t(
            "Settings.Timestamp.Custom",
        ))))
        .collect()
}

impl SettingsPage {
    pub fn new(
        shell: Shell,
        login: Entity<LoginModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let s = engine(cx).settings();
        let mut subs = Vec::new();
        let mut inputs = HashMap::new();
        let text = |v: String| v;
        let fields: Vec<(Field, String, bool)> = vec![
            (
                Field::MatchTolerance,
                s.lyrics.match_tolerance_ms.to_string(),
                false,
            ),
            (
                Field::MergeSeparator,
                s.lyrics.merge_separator.clone(),
                false,
            ),
            (
                Field::LrcFormat,
                s.lyrics.lrc_timestamp_format.clone(),
                false,
            ),
            (
                Field::SrtFormat,
                s.lyrics.srt_timestamp_format.clone(),
                false,
            ),
            (Field::BaiduId, s.translate.baidu_app_id.clone(), false),
            (Field::BaiduSecret, s.translate.baidu_secret.clone(), true),
            (Field::CaiyunToken, s.translate.caiyun_token.clone(), true),
            (Field::ProxyHost, s.network.proxy_host.clone(), false),
            (Field::ProxyPort, s.network.proxy_port.to_string(), false),
            (Field::ProxyUser, s.network.proxy_username.clone(), false),
            (Field::ProxyPassword, s.network.proxy_password.clone(), true),
            (Field::Timeout, s.network.timeout_secs.to_string(), false),
            (
                Field::FileTemplate,
                s.output.file_name_template.clone(),
                false,
            ),
            (
                Field::SingerSeparator,
                s.output.singer_separator.clone(),
                false,
            ),
            (Field::SingerLimit, s.output.singer_limit.to_string(), false),
            (
                Field::ConflictSuffix,
                s.output.conflict_suffix.clone(),
                false,
            ),
            (Field::CacheSize, s.cache.max_size_mb.to_string(), false),
            (
                Field::StartupLoad,
                s.cache.startup_load_limit.to_string(),
                false,
            ),
            (Field::SeedColor, s.general.seed_color.clone(), false),
        ];
        for (f, value, secret) in fields {
            let st = if secret {
                widgets::secret_input("", &text(value), window, cx)
            } else {
                widgets::text_input("", &text(value), window, cx)
            };
            subs.push(cx.subscribe_in(
                &st,
                window,
                move |this, input, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::Change) {
                        let v = input.read(cx).value().to_string();
                        this.on_field(f, v, window, cx);
                    }
                },
            ));
            inputs.insert(f, st);
        }

        let eng = engine(cx);
        let mut cookies = Vec::new();
        for p in eng.registry.all() {
            if matches!(p.descriptor().auth, AuthKind::Cookie { .. }) {
                let id = p.id().clone();
                let value = s
                    .credentials(&id)
                    .get(CRED_COOKIE)
                    .cloned()
                    .unwrap_or_default();
                let st = widgets::secret_input("Cookie", &value, window, cx);
                let pid = id.clone();
                subs.push(cx.subscribe_in(
                    &st,
                    window,
                    move |this, input, ev: &InputEvent, window, cx| {
                        if matches!(ev, InputEvent::Change) {
                            let v = input.read(cx).value().to_string();
                            this.on_cookie(pid.clone(), v, window, cx);
                        }
                    },
                ));
                cookies.push((id, st));
            }
        }

        let mut selects = HashMap::new();
        macro_rules! enum_select {
            ($key:literal, $ty:ty, $current:expr) => {{
                let labels: Vec<SharedString> = <$ty>::ALL
                    .iter()
                    .map(|v| SharedString::from(t(v.i18n_key())))
                    .collect();
                let state = choice(labels.clone(), $current.legacy_value() as usize, window, cx);
                subs.push(cx.subscribe_in(
                    &state,
                    window,
                    |this, _, ev: &SelectEvent<Vec<SharedString>>, window, cx| {
                        if let SelectEvent::Confirm(Some(_)) = ev {
                            this.on_select($key, window, cx);
                        }
                    },
                ));
                selects.insert($key, EnumSelect { state, labels });
            }};
        }
        enum_select!("chinese", ChineseConvert, s.lyrics.chinese);
        enum_select!("verbatim", VerbatimMode, s.lyrics.verbatim);
        enum_select!("lost", TransLostRule, s.lyrics.lost_rule);
        enum_select!("dot", DotType, s.lyrics.dot);
        enum_select!("conflict", FileConflict, s.output.conflict);
        enum_select!("line_ending", LineEnding, s.output.line_ending);

        let lrc_labels = preset_labels(tsfmt::LRC_PRESETS);
        let lrc_ix = tsfmt::LRC_PRESETS
            .iter()
            .position(|p| *p == s.lyrics.lrc_timestamp_format)
            .unwrap_or(tsfmt::LRC_PRESETS.len());
        let lrc_preset = choice(lrc_labels, lrc_ix, window, cx);
        let srt_labels = preset_labels(tsfmt::SRT_PRESETS);
        let srt_ix = tsfmt::SRT_PRESETS
            .iter()
            .position(|p| *p == s.lyrics.srt_timestamp_format)
            .unwrap_or(tsfmt::SRT_PRESETS.len());
        let srt_preset = choice(srt_labels, srt_ix, window, cx);
        for (state, lrc) in [(lrc_preset.clone(), true), (srt_preset.clone(), false)] {
            subs.push(cx.subscribe_in(
                &state,
                window,
                move |this, st, ev: &SelectEvent<Vec<SharedString>>, window, cx| {
                    if let SelectEvent::Confirm(Some(v)) = ev {
                        let presets = if lrc {
                            tsfmt::LRC_PRESETS
                        } else {
                            tsfmt::SRT_PRESETS
                        };
                        let _ = st;
                        if let Some(p) = presets.iter().find(|p| **p == v.as_ref()) {
                            let field = if lrc {
                                Field::LrcFormat
                            } else {
                                Field::SrtFormat
                            };
                            if let Some(input) = this.inputs.get(&field).cloned() {
                                input.update(cx, |i, cx| i.set_value(p.to_string(), window, cx));
                            }
                            this.on_field(field, p.to_string(), window, cx);
                        }
                        cx.notify();
                    }
                },
            ));
        }
        cx.observe(&login, |_, _, cx| cx.notify()).detach();

        Self {
            shell,
            login,
            section: Section::Lyrics,
            inputs,
            cookies,
            selects,
            lrc_preset,
            srt_preset,
            kinds: kinds_order(&s.lyrics.kinds),
            errors: HashMap::new(),
            notice: None,
            cookie_rev: HashMap::new(),
            scroll: ScrollHandle::new(),
            _subs: subs,
        }
    }

    pub fn set_section(&mut self, s: Section, cx: &mut Context<Self>) {
        if self.section != s {
            self.notice = None;
        }
        self.section = s;
        cx.notify();
    }

    /// Saves to disk (called when leaving the settings).
    pub fn commit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
    }

    pub fn focus_cookie(&mut self, p: &ProviderId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, st)) = self.cookies.iter().find(|(id, _)| id == p) {
            st.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = engine(cx).save_settings() {
            self.shell.error(e.to_string(), cx);
        }
    }

    fn update(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        engine(cx).update_settings(f);
        self.save(cx);
        cx.notify();
    }

    fn on_field(&mut self, field: Field, v: String, window: &mut Window, cx: &mut Context<Self>) {
        self.errors.remove(&field);
        let num = |v: &str| v.trim().parse::<i64>().ok();
        let mut err = None;
        match field {
            Field::MatchTolerance => match num(&v).filter(|n| (0..=60_000).contains(n)) {
                Some(n) => self.update(cx, |s| s.lyrics.match_tolerance_ms = n),
                None => err = Some("0 – 60000".to_owned()),
            },
            Field::MergeSeparator => self.update(cx, |s| s.lyrics.merge_separator = v),
            Field::LrcFormat | Field::SrtFormat => {
                let lrc = field == Field::LrcFormat;
                let val = tsfmt::validate(&v, lrc);
                match val.error_key {
                    Some(k) => err = Some(t(k)),
                    None => self.update(cx, |s| {
                        if lrc {
                            s.lyrics.lrc_timestamp_format = v.clone()
                        } else {
                            s.lyrics.srt_timestamp_format = v.clone()
                        }
                    }),
                }
            }
            Field::BaiduId => self.update(cx, |s| s.translate.baidu_app_id = v.trim().into()),
            Field::BaiduSecret => self.update(cx, |s| s.translate.baidu_secret = v.trim().into()),
            Field::CaiyunToken => self.update(cx, |s| s.translate.caiyun_token = v.trim().into()),
            // Network fields take effect with "Apply".
            Field::ProxyHost | Field::ProxyUser | Field::ProxyPassword => {}
            Field::ProxyPort => {
                if num(&v).filter(|n| (1..=65535).contains(n)).is_none() {
                    err = Some(t("Message.InvalidPort"));
                }
            }
            Field::Timeout => match num(&v).filter(|n| (1..=600).contains(n)) {
                Some(n) => self.update(cx, |s| s.network.timeout_secs = n as u64),
                None => err = Some("1 – 600".into()),
            },
            Field::FileTemplate => {
                if v.trim().is_empty() {
                    err = Some(t("Settings.Timestamp.Error.Empty"));
                } else {
                    self.update(cx, |s| s.output.file_name_template = v)
                }
            }
            Field::SingerSeparator => self.update(cx, |s| s.output.singer_separator = v),
            Field::SingerLimit => match num(&v).filter(|n| *n >= -1) {
                Some(n) => self.update(cx, |s| s.output.singer_limit = n as i32),
                None => err = Some(t("UI.Extra13")),
            },
            Field::ConflictSuffix => self.update(cx, |s| s.output.conflict_suffix = v),
            Field::CacheSize => match num(&v).filter(|n| (1..=2048).contains(n)) {
                Some(n) => self.update(cx, |s| s.cache.max_size_mb = n as u32),
                None => err = Some(t("Status.Settings.CacheRangeInvalid")),
            },
            Field::StartupLoad => match num(&v).filter(|n| (0..=5000).contains(n)) {
                Some(n) => self.update(cx, |s| s.cache.startup_load_limit = n as u32),
                None => err = Some("0 – 5000".into()),
            },
            Field::SeedColor => {
                let h = v.trim().trim_start_matches('#');
                if h.len() == 6 && u32::from_str_radix(h, 16).is_ok() {
                    self.update(cx, |s| {
                        s.general.seed_color = format!("#{}", h.to_uppercase())
                    });
                    self.shell.settings_changed(window, cx);
                } else {
                    err = Some("#RRGGBB".into());
                }
            }
        }
        if let Some(e) = err {
            self.errors.insert(field, e);
        }
        cx.notify();
    }

    fn on_select(&mut self, key: &'static str, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(sel) = self.selects.get(key) else {
            return;
        };
        let Some(i) = choice_index(&sel.state, &sel.labels, cx) else {
            return;
        };
        let i = i as i64;
        self.update(cx, |s| match key {
            "chinese" => s.lyrics.chinese = ChineseConvert::from_legacy(i).unwrap_or_default(),
            "verbatim" => s.lyrics.verbatim = VerbatimMode::from_legacy(i).unwrap_or_default(),
            "lost" => s.lyrics.lost_rule = TransLostRule::from_legacy(i).unwrap_or_default(),
            "dot" => s.lyrics.dot = DotType::from_legacy(i).unwrap_or_default(),
            "conflict" => s.output.conflict = FileConflict::from_legacy(i).unwrap_or_default(),
            "line_ending" => s.output.line_ending = LineEnding::from_legacy(i).unwrap_or_default(),
            _ => {}
        });
    }

    /// Stores a cookie and checks it about 800 ms after typing stops.
    fn on_cookie(&mut self, p: ProviderId, v: String, window: &mut Window, cx: &mut Context<Self>) {
        let cookie = lyricbridge_core::login::normalize_cookie(&v);
        let pid = p.clone();
        self.update(cx, |s| s.set_credential(&pid, CRED_COOKIE, cookie));
        let rev = self.cookie_rev.entry(p.clone()).or_default();
        *rev += 1;
        let rev = *rev;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(800))
                .await;
            this.update(cx, |this, cx| {
                if this.cookie_rev.get(&p) == Some(&rev) {
                    this.login.update(cx, |l, cx| l.check(p, cx));
                }
            })
            .ok();
        })
        .detach();
    }

    fn set_kinds(&mut self, cx: &mut Context<Self>) {
        let kinds: Vec<LyricKind> = self
            .kinds
            .iter()
            .filter(|(_, on)| *on)
            .map(|(k, _)| *k)
            .collect();
        self.update(cx, |s| s.lyrics.kinds = kinds);
    }

    // ----- building blocks -----------------------------------------------------------------------------------

    fn input(&self, f: Field) -> AnyElement {
        Input::new(&self.inputs[&f]).into_any_element()
    }

    fn masked(&self, f: Field) -> AnyElement {
        Input::new(&self.inputs[&f])
            .mask_toggle()
            .into_any_element()
    }

    fn select(&self, key: &'static str, w: f32) -> AnyElement {
        Select::new(&self.selects[key].state)
            .w(px(w))
            .into_any_element()
    }

    fn group(
        &self,
        title: String,
        hint: Option<String>,
        rows: Vec<AnyElement>,
        cx: &App,
    ) -> AnyElement {
        let c = md(cx).c;
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(4.))
                    .child(section_title(title, cx))
                    .when_some(hint, |d, h| {
                        d.child(
                            div()
                                .typo(Type::BodySmall)
                                .text_color(c.on_surface_variant)
                                .child(h),
                        )
                    }),
            )
            .child(
                card(CardKind::Outlined, cx)
                    .flex()
                    .flex_col()
                    .py(px(4.))
                    .children(rows),
            )
            .into_any_element()
    }

    fn row(
        &self,
        title: String,
        hint: Option<String>,
        control: impl IntoElement,
        cx: &App,
    ) -> AnyElement {
        setting_row(title, hint.map(SharedString::from), control, cx).into_any_element()
    }

    /// A row whose control is a text field of fixed width, with its validation error under it.
    fn field_row(
        &self,
        title: String,
        hint: Option<String>,
        f: Field,
        width: f32,
        cx: &App,
    ) -> AnyElement {
        let c = md(cx).c;
        let err = self.errors.get(&f).cloned();
        self.row(
            title,
            hint,
            div()
                .flex()
                .flex_col()
                .w(px(width))
                .gap(px(2.))
                .child(self.input(f))
                .when_some(err, |d, e| {
                    d.child(div().typo(Type::BodySmall).text_color(c.error).child(e))
                }),
            cx,
        )
    }

    fn switch_row(
        &self,
        id: &'static str,
        title: String,
        hint: Option<String>,
        value: bool,
        apply: fn(&mut Settings, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.row(
            title,
            hint,
            Switch::new(id, value).on_change(cx.listener(move |this, v: &bool, _, cx| {
                let v = *v;
                this.update(cx, |s| apply(s, v));
            })),
            cx,
        )
    }

    // ----- sections ------------------------------------------------------------------------------------------

    fn timestamp_editor(&self, lrc: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = md(cx).c;
        let field = if lrc {
            Field::LrcFormat
        } else {
            Field::SrtFormat
        };
        let value = self.inputs[&field].read(cx).value().to_string();
        let validation = tsfmt::validate(&value, lrc);
        let s = engine(cx).settings();
        let preview = if validation.is_valid() {
            Timestamp(83_456).format(&value, s.lyrics.dot)
        } else {
            String::new()
        };
        let preset = if lrc {
            &self.lrc_preset
        } else {
            &self.srt_preset
        };
        let tokens = div()
            .flex()
            .gap(px(6.))
            .children(tsfmt::TOKENS.iter().map(|tok| {
                let tok = *tok;
                Chip::new(SharedString::from(format!("tok-{lrc}-{tok}")), tok).on_click(
                    cx.listener(move |this, _, window, cx| {
                        let input = this.inputs[&field].clone();
                        let (text, range) = {
                            let st = input.read(cx);
                            (st.value().to_string(), st.selected_range())
                        };
                        let (new, caret) = tsfmt::insert_token(&text, tok, range.start, range.end);
                        input.update(cx, |i, cx| {
                            i.set_value(new.clone(), window, cx);
                            i.set_selected_range(caret..caret, cx);
                        });
                        this.on_field(field, new, window, cx);
                    }),
                )
            }));
        let message = match (validation.error_key, validation.warning_key) {
            (Some(e), _) => Some((t(e), c.error)),
            (None, Some(w)) => Some((t(w), c.warning)),
            _ => None,
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .w(px(120.))
                            .typo(Type::BodyLarge)
                            .text_color(c.on_surface)
                            .child(t(if lrc {
                                "UI.LrcTimestamp"
                            } else {
                                "UI.SrtTimestamp"
                            })),
                    )
                    .child(Select::new(preset).w(px(170.)))
                    .child(div().w(px(200.)).child(self.input(field)))
                    .child(
                        badge(
                            if preview.is_empty() {
                                "—".to_owned()
                            } else {
                                preview
                            },
                            Tone::Info,
                            cx,
                        )
                        .font_family("monospace"),
                    ),
            )
            .child(div().pl(px(132.)).child(tokens))
            .when_some(message, |d, (m, col)| {
                d.child(
                    div()
                        .pl(px(132.))
                        .typo(Type::BodySmall)
                        .text_color(col)
                        .child(m),
                )
            })
            .into_any_element()
    }

    fn render_lyrics(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = md(cx).c;
        let s = engine(cx).settings();
        let n = self.kinds.len();
        let kinds = div()
            .flex()
            .flex_col()
            .children(self.kinds.iter().enumerate().map(|(i, (k, on))| {
                let on = *on;
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(48.))
                    .px(px(8.))
                    .child(
                        Checkbox::new(SharedString::from(format!("kind-{i}")), on).on_change(
                            cx.listener(move |this, v: &bool, _, cx| {
                                this.kinds[i].1 = *v;
                                // Keep the selected kinds first.
                                let (mut sel, rest): (Vec<_>, Vec<_>) =
                                    this.kinds.iter().cloned().partition(|(_, on)| *on);
                                sel.extend(rest);
                                this.kinds = sel;
                                this.set_kinds(cx);
                            }),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .typo(Type::BodyLarge)
                            .text_color(if on {
                                c.on_surface
                            } else {
                                c.on_surface_variant
                            })
                            .child(t(k.i18n_key())),
                    )
                    .child(
                        IconButton::new(SharedString::from(format!("kind-up-{i}")), "arrow_upward")
                            .small()
                            .disabled(i == 0 || !on)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.kinds.swap(i, i - 1);
                                this.set_kinds(cx);
                            })),
                    )
                    .child(
                        IconButton::new(
                            SharedString::from(format!("kind-down-{i}")),
                            "arrow_downward",
                        )
                        .small()
                        .disabled(i + 1 >= n || !on || !self.kinds[i + 1].1)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.kinds.swap(i, i + 1);
                            this.set_kinds(cx);
                        })),
                    )
            }));
        vec![
            self.group(
                t("Settings.Group.General"),
                None,
                vec![
                    self.row(
                        t("UI.ChineseProcessing"),
                        None,
                        self.select("chinese", 180.),
                        cx,
                    ),
                    self.row(
                        t("UI.VerbatimLyrics"),
                        None,
                        self.select("verbatim", 180.),
                        cx,
                    ),
                    self.row(
                        t("UI.MissingTranslation"),
                        None,
                        self.select("lost", 180.),
                        cx,
                    ),
                    self.field_row(
                        t("UI.MatchPrecision"),
                        None,
                        Field::MatchTolerance,
                        180.,
                        cx,
                    ),
                    self.field_row(
                        t("UI.MergeSeparator"),
                        None,
                        Field::MergeSeparator,
                        180.,
                        cx,
                    ),
                    self.switch_row(
                        "skip-empty",
                        t("UI.SkipEmptyLyrics"),
                        None,
                        s.lyrics.ignore_empty,
                        |s, v| s.lyrics.ignore_empty = v,
                        cx,
                    ),
                ],
                cx,
            ),
            self.group(
                t("UI.TimestampFormat"),
                None,
                vec![
                    self.timestamp_editor(true, cx),
                    divider(cx).into_any_element(),
                    self.timestamp_editor(false, cx),
                    divider(cx).into_any_element(),
                    self.row(t("UI.MillisecondRule"), None, self.select("dot", 180.), cx),
                ],
                cx,
            ),
            self.group(
                t("Settings.LyricTypes"),
                Some(t("Settings.LyricTypesHint")),
                vec![kinds.into_any_element()],
                cx,
            ),
        ]
    }

    fn render_extensions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = md(cx).c;
        let eng = engine(cx);
        let mut cookie_rows = Vec::new();
        for (p, st) in &self.cookies {
            let login = self.login.read(cx);
            let checking = login.checking.contains(p);
            let status = login.status.get(p).cloned();
            let (label, tone, detail) = if checking {
                (
                    t("Login.State.Checking"),
                    Tone::Neutral,
                    t("Login.Detail.Checking"),
                )
            } else {
                match status {
                    Some(LoginStatus::Valid { nickname }) => (
                        nickname
                            .map(|n| tf("Login.State.ValidAs", &[&n]))
                            .unwrap_or_else(|| t("Login.State.Valid")),
                        Tone::Success,
                        t("Login.Detail.Valid"),
                    ),
                    Some(LoginStatus::Invalid) => (
                        t("Login.State.Invalid"),
                        Tone::Error,
                        t("Login.Detail.Invalid"),
                    ),
                    Some(LoginStatus::Malformed) => (
                        t("Login.State.Malformed"),
                        Tone::Warning,
                        t(if *p == ProviderId::QQ {
                            "Login.Detail.MalformedQq"
                        } else {
                            "Login.Detail.MalformedNetEase"
                        }),
                    ),
                    Some(LoginStatus::Unknown { reason }) => (
                        t("Login.State.Unknown"),
                        Tone::Warning,
                        tf("Login.Detail.Unknown", &[&reason]),
                    ),
                    _ => (
                        t("Login.State.NotConfigured"),
                        Tone::Neutral,
                        t("Login.Detail.NotConfigured"),
                    ),
                }
            };
            let website = eng.registry.get(p).and_then(|x| x.descriptor().website);
            let pid = p.clone();
            cookie_rows.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(16.))
                    .py(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .typo(Type::BodyLarge)
                                    .text_color(c.on_surface)
                                    .child(format!("{} Cookie", provider_name(p, cx))),
                            )
                            .child(badge(label, tone, cx))
                            .child(div().flex_1())
                            .child(
                                Button::new(
                                    SharedString::from(format!("recheck-{p}")),
                                    t("Login.Recheck"),
                                )
                                .text()
                                .compact()
                                .icon("refresh")
                                .disabled(checking)
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        let p = pid.clone();
                                        this.login.update(cx, |l, cx| l.check(p, cx));
                                    },
                                )),
                            )
                            .when_some(website, |d, url| {
                                d.child(
                                    Button::new(
                                        SharedString::from(format!("site-{p}")),
                                        t("Login.OpenWebsite"),
                                    )
                                    .text()
                                    .compact()
                                    .icon("open_in_new")
                                    .on_click(move |_, _, cx| cx.open_url(url)),
                                )
                            }),
                    )
                    .child(Input::new(st).mask_toggle())
                    .child(
                        div()
                            .typo(Type::BodySmall)
                            .text_color(c.on_surface_variant)
                            .child(detail),
                    )
                    .into_any_element(),
            );
        }
        let providers = eng
            .registry
            .descriptors()
            .map(|d| {
                let kinds = |k: &[SearchKind]| {
                    k.iter()
                        .map(|k| t(k.i18n_key()))
                        .collect::<Vec<_>>()
                        .join(" / ")
                };
                let mut chips: Vec<AnyElement> = Vec::new();
                if d.capabilities.verbatim {
                    chips.push(badge(t("UI.VerbatimLyrics"), Tone::Info, cx).into_any_element());
                }
                if d.capabilities.translation {
                    chips.push(
                        badge(t("Enum.LyricsTypeEnum.ORIGIN_TRANS"), Tone::Info, cx)
                            .into_any_element(),
                    );
                }
                if d.capabilities.transliteration {
                    chips.push(
                        badge(t("Enum.LyricsTypeEnum.TRANSLITERATION"), Tone::Info, cx)
                            .into_any_element(),
                    );
                }
                if d.capabilities.song_link {
                    chips.push(badge(t("UI.DownloadLink"), Tone::Success, cx).into_any_element());
                }
                setting_row(
                    format!("{}  ·  {}", provider_name(&d.id, cx), d.id),
                    Some(
                        format!(
                            "{}: {}",
                            t("UI.SearchType"),
                            kinds(d.capabilities.search_kinds)
                        )
                        .into(),
                    ),
                    div().flex().gap(px(4.)).children(chips),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        vec![
            self.group(
                t("Settings.Group.Translate"),
                Some(t("Settings.Group.TranslateHint")),
                vec![
                    self.field_row(t("UI.Extra08"), None, Field::BaiduId, 320., cx),
                    self.row(
                        t("UI.Extra09"),
                        None,
                        div().w(px(320.)).child(self.masked(Field::BaiduSecret)),
                        cx,
                    ),
                    self.row(
                        t("UI.Extra10"),
                        None,
                        div().w(px(320.)).child(self.masked(Field::CaiyunToken)),
                        cx,
                    ),
                ],
                cx,
            ),
            self.group(
                t("Settings.Group.Cookie"),
                Some(t("Settings.Group.CookieHint")),
                cookie_rows,
                cx,
            ),
            self.group(
                t("Settings.ProvidersTitle"),
                Some(t("Settings.ProvidersHint")),
                providers,
                cx,
            ),
        ]
    }

    fn apply_proxy(&mut self, test: bool, window: &mut Window, cx: &mut Context<Self>) {
        let get =
            |this: &Self, f: Field, cx: &App| this.inputs[&f].read(cx).value().trim().to_string();
        let host = get(self, Field::ProxyHost, cx);
        let port: Option<u16> = get(self, Field::ProxyPort, cx)
            .parse()
            .ok()
            .filter(|p| *p > 0);
        let user = get(self, Field::ProxyUser, cx);
        let pass = self.inputs[&Field::ProxyPassword]
            .read(cx)
            .value()
            .to_string();
        let mode = engine(cx).settings().network.proxy_mode;
        if mode == ProxyMode::Http && (host.is_empty() || port.is_none()) {
            self.notice = Some((t("Status.Settings.ProxyInvalid"), Tone::Error));
            cx.notify();
            return;
        }
        self.update(cx, |s| {
            s.network.proxy_host = host;
            if let Some(p) = port {
                s.network.proxy_port = p;
            }
            s.network.proxy_username = user;
            s.network.proxy_password = pass;
        });
        if !test {
            self.notice = Some((t("Status.Settings.ProxyApplied"), Tone::Success));
            cx.notify();
            return;
        }
        self.notice = Some((t("Status.Settings.ProxyTesting"), Tone::Neutral));
        cx.notify();
        let http = engine(cx).http();
        cx.spawn_in(window, async move |this, cx| {
            let r = io(async move { lyricbridge_core::http::test_connectivity(&http).await }).await;
            this.update(cx, |this, cx| {
                this.notice = Some(match r {
                    Ok(code) if code < 500 => (t("Status.Settings.ProxySuccess"), Tone::Success),
                    Ok(code) => (
                        tf("Status.Settings.ProxyHttpFailed", &[&code.to_string()]),
                        Tone::Error,
                    ),
                    Err(e) => (
                        tf("Status.Settings.ProxyFailed", &[&e.to_string()]),
                        Tone::Error,
                    ),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn render_network(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = engine(cx).settings();
        let http = s.network.proxy_mode == ProxyMode::Http;
        let mut mode = Segmented::new("proxy-mode")
            .selected(s.network.proxy_mode.legacy_value() as usize)
            .on_change(cx.listener(|this, i: &usize, _, cx| {
                let m = ProxyMode::from_legacy(*i as i64).unwrap_or_default();
                this.update(cx, |s| s.network.proxy_mode = m);
            }));
        for m in ProxyMode::ALL {
            mode = mode.item(t(m.i18n_key()), true);
        }
        let mut rows = vec![self.row(t("UI.Type"), Some(t("UI.ProxyHelp")), mode, cx)];
        if http {
            rows.push(self.field_row(t("UI.Address"), None, Field::ProxyHost, 260., cx));
            rows.push(self.field_row(t("UI.Port"), None, Field::ProxyPort, 120., cx));
            rows.push(self.field_row(t("UI.Username"), None, Field::ProxyUser, 260., cx));
            rows.push(self.row(
                t("UI.Password"),
                None,
                div().w(px(260.)).child(self.masked(Field::ProxyPassword)),
                cx,
            ));
        }
        rows.push(self.field_row(t("Settings.Timeout"), None, Field::Timeout, 120., cx));
        rows.push(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .px(px(16.))
                .py(px(12.))
                .child(
                    Button::new("proxy-test", t("Settings.ProxyTest"))
                        .outlined()
                        .icon("lan")
                        .on_click(cx.listener(|this, _, w, cx| this.apply_proxy(true, w, cx))),
                )
                .child(
                    Button::new("proxy-apply", t("Settings.Apply"))
                        .icon("check")
                        .on_click(cx.listener(|this, _, w, cx| this.apply_proxy(false, w, cx))),
                )
                .into_any_element(),
        );
        vec![self.group(t("UI.ProxySettings"), Some(t("UI.ProxyRestart")), rows, cx)]
    }

    fn folder_row(
        &self,
        id: &'static str,
        title: String,
        path: String,
        choose: fn(&mut Settings, String),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p2 = path.clone();
        self.row(
            title,
            Some(if path.is_empty() {
                "—".into()
            } else {
                path.clone()
            }),
            div()
                .flex()
                .gap(px(4.))
                .child(
                    Button::new(
                        SharedString::from(format!("{id}-choose")),
                        t("Settings.Choose"),
                    )
                    .outlined()
                    .compact()
                    .icon("folder")
                    .on_click(cx.listener(move |_, _, window, cx| {
                        cx.spawn_in(window, async move |this, cx| {
                            if let Some(f) = widgets::pick_folder(cx).await {
                                this.update(cx, |this, cx| {
                                    this.update(cx, |s| choose(s, f.display().to_string()))
                                })
                                .ok();
                            }
                        })
                        .detach();
                    })),
                )
                .child(
                    Button::new(SharedString::from(format!("{id}-open")), t("Settings.Open"))
                        .text()
                        .compact()
                        .icon("open_in_new")
                        .disabled(p2.is_empty())
                        .on_click(move |_, _, cx| cx.open_with_system(std::path::Path::new(&p2))),
                ),
            cx,
        )
    }

    fn render_download(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = md(cx).c;
        let eng = engine(cx);
        let s = eng.settings();
        let cache_dir = eng.paths.cache_dir(&s).display().to_string();
        let (n, bytes) = eng.disk().usage();
        let help = [
            "Help.Output.Index",
            "Help.Output.Id",
            "Help.Output.Name",
            "Help.Output.Singer",
            "Help.Output.Album",
            "Help.Output.FillFunction",
        ]
        .iter()
        .map(|k| t(k))
        .collect::<Vec<_>>()
        .join("   ");
        vec![
            self.group(
                t("UI.DownloadBehavior"),
                Some(t("UI.DownloadHelp")),
                vec![
                    self.switch_row(
                        "skip-pure",
                        t("UI.SkipInstrumental"),
                        None,
                        s.output.skip_pure_music,
                        |s, v| s.output.skip_pure_music = v,
                        cx,
                    ),
                    self.switch_row(
                        "sep-isolated",
                        t("UI.SeparateIsolated"),
                        None,
                        s.lyrics.separate_isolated,
                        |s, v| s.lyrics.separate_isolated = v,
                        cx,
                    ),
                    self.switch_row(
                        "dl-extras",
                        t("UI.DownloadExtras"),
                        None,
                        s.output.download_cover_and_audio,
                        |s, v| s.output.download_cover_and_audio = v,
                        cx,
                    ),
                ],
                cx,
            ),
            self.group(
                t("Settings.Group.Naming"),
                None,
                vec![
                    self.field_row(t("UI.FileName"), Some(help), Field::FileTemplate, 320., cx),
                    self.field_row(
                        t("UI.ArtistSeparator"),
                        None,
                        Field::SingerSeparator,
                        120.,
                        cx,
                    ),
                    self.field_row(
                        t("UI.ArtistLimit"),
                        Some(t("UI.Extra13")),
                        Field::SingerLimit,
                        120.,
                        cx,
                    ),
                    self.row(t("UI.Extra14"), None, self.select("conflict", 200.), cx),
                    self.field_row(
                        t("UI.Extra15"),
                        Some(t("UI.Extra16")),
                        Field::ConflictSuffix,
                        160.,
                        cx,
                    ),
                    self.row(
                        t("Settings.LineEnding"),
                        None,
                        self.select("line_ending", 200.),
                        cx,
                    ),
                    self.folder_row(
                        "out",
                        t("UI.Extra17"),
                        s.output.folder.clone(),
                        |s, f| s.output.folder = f,
                        cx,
                    ),
                ],
                cx,
            ),
            self.group(
                t("UI.Extra19"),
                Some(tf(
                    "Settings.CacheUsage",
                    &[
                        &n.to_string(),
                        &format!("{:.1} MB", bytes as f64 / 1048576.0),
                    ],
                )),
                vec![
                    self.folder_row(
                        "cache",
                        t("UI.Extra20"),
                        cache_dir,
                        |s, f| s.cache.folder = f,
                        cx,
                    ),
                    self.field_row(t("UI.Extra23"), None, Field::CacheSize, 120., cx),
                    self.field_row(
                        t("Settings.StartupLoad"),
                        None,
                        Field::StartupLoad,
                        120.,
                        cx,
                    ),
                    div()
                        .flex()
                        .justify_end()
                        .px(px(16.))
                        .py(px(8.))
                        .child(
                            Button::new("clear-cache", t("Settings.ClearCache"))
                                .outlined()
                                .icon("delete")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let eng = engine(cx);
                                    let n = eng.disk().clear();
                                    eng.memory.clear();
                                    this.notice = Some((
                                        tf("Status.Batch.DeleteComplete", &[&n.to_string()]),
                                        Tone::Success,
                                    ));
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                ],
                cx,
            ),
            div()
                .typo(Type::BodySmall)
                .text_color(c.on_surface_variant)
                .into_any_element(),
        ]
    }

    fn render_application(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let eng = engine(cx);
        let s = eng.settings();
        let mut theme = Segmented::new("theme")
            .selected(s.general.theme.legacy_value() as usize)
            .on_change(cx.listener(|this, i: &usize, window, cx| {
                let m = ThemeMode::from_legacy(*i as i64).unwrap_or_default();
                this.update(cx, |s| s.general.theme = m);
                this.shell.settings_changed(window, cx);
            }));
        for m in ThemeMode::ALL {
            theme = theme.item(t(m.i18n_key()), true);
        }
        let lang_ix = LANGUAGES
            .iter()
            .position(|(code, _)| *code == s.general.language)
            .unwrap_or(0);
        let mut lang = Segmented::new("lang")
            .selected(lang_ix)
            .on_change(cx.listener(|this, i: &usize, window, cx| {
                let code = LANGUAGES[*i].0.to_owned();
                this.update(cx, |s| s.general.language = code);
                this.shell.settings_changed(window, cx);
            }));
        for (_, name) in LANGUAGES {
            lang = lang.item(*name, true);
        }
        let swatches = [
            "#6750A4", "#006A6A", "#B3261E", "#386A20", "#7D5260", "#00639B",
        ];
        let seed_row = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .children(swatches.iter().map(|hex| {
                let hex = *hex;
                let col: gpui::Hsla = gpui::rgb(u32::from_str_radix(&hex[1..], 16).unwrap()).into();
                let selected = s.general.seed_color.eq_ignore_ascii_case(hex);
                div()
                    .id(SharedString::from(format!("seed-{hex}")))
                    .size(px(28.))
                    .rounded_full()
                    .bg(col)
                    .when(selected, |d| d.border_2().border_color(md(cx).c.on_surface))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(i) = this.inputs.get(&Field::SeedColor).cloned() {
                            i.update(cx, |i, cx| i.set_value(hex, window, cx));
                        }
                        this.on_field(Field::SeedColor, hex.into(), window, cx);
                    }))
            }))
            .child(div().w(px(110.)).child(self.input(Field::SeedColor)));
        let config = eng.paths.config_file.display().to_string();
        let data_dir = eng.paths.data_dir.display().to_string();
        let log_dir = eng.paths.log_dir.clone();
        let update_enabled = lyricbridge_core::update::is_enabled();
        let mut behavior = vec![
            self.switch_row(
                "aggregated",
                t("UI.Extra24"),
                None,
                s.general.aggregated_search,
                |s, v| s.general.aggregated_search = v,
                cx,
            ),
            self.switch_row(
                "clipboard",
                t("UI.Extra25"),
                None,
                s.general.auto_read_clipboard,
                |s, v| s.general.auto_read_clipboard = v,
                cx,
            ),
            self.switch_row(
                "confirm-exit",
                t("UI.Extra27"),
                None,
                s.general.confirm_before_exit,
                |s, v| s.general.confirm_before_exit = v,
                cx,
            ),
        ];
        if update_enabled {
            behavior.push(self.switch_row(
                "auto-update",
                t("UI.Extra26"),
                None,
                s.general.auto_check_update,
                |s, v| s.general.auto_check_update = v,
                cx,
            ));
            behavior.push(
                self.row(
                    t("UI.Extra29"),
                    Some(format!("v{}", lyricbridge_core::update::CURRENT_VERSION)),
                    Button::new("check-update", t("UI.Extra29"))
                        .outlined()
                        .compact()
                        .icon("sync")
                        .on_click(cx.listener(|_, _, window, cx| {
                            let http = engine(cx).http();
                            cx.spawn_in(window, async move |this, cx| {
                                let r =
                                    io(async move { lyricbridge_core::update::check(&http).await })
                                        .await;
                                this.update(cx, |this, cx| {
                                    this.notice = Some(match r {
                                        Ok(Some(rel)) => (
                                            format!(
                                                "{} {} — {}",
                                                t("Update.NewVersion"),
                                                rel.version,
                                                rel.url
                                            ),
                                            Tone::Info,
                                        ),
                                        Ok(None) => {
                                            (t("Error.THIS_IS_LATEST_VERSION"), Tone::Success)
                                        }
                                        Err(_) => {
                                            (t("Error.GET_LATEST_VERSION_FAILED"), Tone::Error)
                                        }
                                    });
                                    cx.notify();
                                })
                                .ok();
                            })
                            .detach();
                        })),
                    cx,
                ),
            );
        }
        let cfg2 = eng.paths.config_file.clone();
        vec![
            self.group(
                t("Settings.Group.Appearance"),
                None,
                vec![
                    self.row(t("UI.Extra28"), None, theme, cx),
                    self.row(
                        t("Settings.SeedColor"),
                        Some(t("Settings.SeedColorHint")),
                        seed_row,
                        cx,
                    ),
                    self.row(t("UI.Language"), Some(t("UI.LanguageRestart")), lang, cx),
                ],
                cx,
            ),
            self.group(t("Settings.Group.Behavior"), None, behavior, cx),
            self.group(
                t("Settings.Group.ConfigAndLogs"),
                None,
                vec![
                    self.row(
                        t("UI.Extra34"),
                        Some(short_path(&config, 80)),
                        Button::new("open-config", t("Settings.Open"))
                            .text()
                            .compact()
                            .icon("open_in_new")
                            .on_click(move |_, _, cx| cx.reveal_path(&cfg2)),
                        cx,
                    ),
                    self.row(
                        t("Settings.DataDir"),
                        Some(short_path(&data_dir, 80)),
                        div(),
                        cx,
                    ),
                    self.switch_row(
                        "file-log",
                        t("UI.EnableFileLogging"),
                        Some(log_dir.display().to_string()),
                        s.general.enable_file_logging,
                        |s, v| s.general.enable_file_logging = v,
                        cx,
                    ),
                    self.row(
                        String::new(),
                        None,
                        Button::new("open-logs", t("Settings.Open"))
                            .text()
                            .compact()
                            .icon("folder_open")
                            .on_click(move |_, _, cx| {
                                let _ = std::fs::create_dir_all(&log_dir);
                                cx.open_with_system(&log_dir)
                            }),
                        cx,
                    ),
                ],
                cx,
            ),
        ]
    }

    fn render_shortcuts(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = md(cx).c;
        let mut groups: Vec<(&str, Vec<(&str, &str)>)> = Vec::new();
        for (g, action, keys) in shortcut_table() {
            match groups.iter_mut().find(|(name, _)| *name == g) {
                Some((_, v)) => v.push((action, keys)),
                None => groups.push((g, vec![(action, keys)])),
            }
        }
        groups
            .into_iter()
            .map(|(g, items)| {
                let rows = items
                    .into_iter()
                    .map(|(a, k)| {
                        setting_row(
                            t(a),
                            None,
                            div()
                                .px(px(10.))
                                .py(px(4.))
                                .rounded(shape::S)
                                .bg(c.surface_container_high)
                                .border_1()
                                .border_color(c.outline_variant)
                                .typo(Type::LabelLarge)
                                .font_family("monospace")
                                .child(k),
                            cx,
                        )
                        .into_any_element()
                    })
                    .collect();
                self.group(t(g), Some(t(&format!("{g}Hint"))), rows, cx)
            })
            .collect()
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        let body = match self.section {
            Section::Lyrics => self.render_lyrics(cx),
            Section::Extensions => self.render_extensions(cx),
            Section::Network => self.render_network(cx),
            Section::Download => self.render_download(cx),
            Section::Application => self.render_application(cx),
            Section::Shortcuts => self.render_shortcuts(cx),
        };
        let notice = self.notice.clone();
        div()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .p(px(24.))
                    .max_w(px(960.))
                    .child(page_header(
                        format!("{} · {}", t("Nav.Settings"), t(self.section.label_key())),
                        None,
                        cx,
                    ))
                    .when_some(notice, |d, (m, tone)| {
                        let (bg, fg) = tone_colors(tone, cx);
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .p(px(12.))
                                .rounded(shape::M)
                                .bg(bg)
                                .text_color(fg)
                                .typo(Type::BodyMedium)
                                .child(Icon::new("info").size(px(20.)).color(fg))
                                .child(div().flex_1().child(m))
                                .child(IconButton::new("notice-close", "close").small().on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.notice = None;
                                        cx.notify();
                                    }),
                                )),
                        )
                    })
                    .children(body)
                    .child(div().h(px(24.)).text_color(c.surface)),
            )
    }
}

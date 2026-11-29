//! Models shared by several pages: the download manager list and the sign-in states.

use std::collections::{HashMap, HashSet};

use gpui::{Context, EventEmitter};
use lyricbridge_core::engine::SongItem;
use lyricbridge_core::provider::{LoginStatus, ProviderId};

use crate::runtime::{engine, io};

/// State of a download manager row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowState {
    Ready,
    Saved,
    Failed(String),
    Skipped(String),
}

#[derive(Clone, Debug)]
pub struct Row {
    pub item: SongItem,
    pub state: RowState,
    pub checked: bool,
}

pub type SongKey = (ProviderId, String);

/// Every song searched in this session (and restored from the cache): the download manager.
#[derive(Default)]
pub struct Library {
    pub rows: Vec<Row>,
    /// Text of the last search that added songs.
    pub query: String,
}

pub enum LibraryEvent {
    Changed,
}

impl EventEmitter<LibraryEvent> for Library {}

impl Library {
    /// Adds songs at the top (a song already listed moves up and keeps its check state).
    pub fn add(
        &mut self,
        items: Vec<SongItem>,
        query: Option<String>,
        check: bool,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty() {
            return;
        }
        let keys: HashSet<SongKey> = items.iter().map(|i| i.key()).collect();
        let (re_added, mut rest): (Vec<Row>, Vec<Row>) = std::mem::take(&mut self.rows)
            .into_iter()
            .partition(|r| keys.contains(&r.item.key()));
        let old: HashMap<SongKey, Row> = re_added.into_iter().map(|r| (r.item.key(), r)).collect();
        let mut fresh: Vec<Row> = items
            .into_iter()
            .map(|item| {
                let k = item.key();
                match old.get(&k) {
                    Some(r) => Row {
                        item,
                        state: r.state.clone(),
                        checked: check || r.checked,
                    },
                    None => Row {
                        item,
                        state: RowState::Ready,
                        checked: check,
                    },
                }
            })
            .collect();
        fresh.append(&mut rest);
        self.rows = fresh;
        if let Some(q) = query {
            self.query = q;
        }
        cx.emit(LibraryEvent::Changed);
        cx.notify();
    }

    /// Adds songs restored from the cache at the bottom, skipping ones already listed.
    pub fn restore(&mut self, items: Vec<SongItem>, cx: &mut Context<Self>) {
        let known: HashSet<SongKey> = self.rows.iter().map(|r| r.item.key()).collect();
        self.rows.extend(
            items
                .into_iter()
                .filter(|i| !known.contains(&i.key()))
                .map(|item| Row {
                    item,
                    state: RowState::Ready,
                    checked: false,
                }),
        );
        cx.emit(LibraryEvent::Changed);
        cx.notify();
    }

    pub fn find(&self, key: &SongKey) -> Option<&Row> {
        self.rows.iter().find(|r| r.item.key() == *key)
    }

    pub fn set_state(&mut self, key: &SongKey, state: RowState, cx: &mut Context<Self>) {
        if let Some(r) = self.rows.iter_mut().find(|r| r.item.key() == *key) {
            r.state = state;
            cx.notify();
        }
    }

    pub fn remove(&mut self, keys: &HashSet<SongKey>, cx: &mut Context<Self>) {
        self.rows.retain(|r| !keys.contains(&r.item.key()));
        cx.emit(LibraryEvent::Changed);
        cx.notify();
    }

    /// Ticks exactly the given songs.
    pub fn check_only(&mut self, keys: &HashSet<SongKey>, cx: &mut Context<Self>) {
        for r in &mut self.rows {
            r.checked = keys.contains(&r.item.key());
        }
        cx.notify();
    }
}

/// Sign-in state of every provider with an account; the newest check wins.
#[derive(Default)]
pub struct LoginModel {
    pub status: HashMap<ProviderId, LoginStatus>,
    pub checking: HashSet<ProviderId>,
    revision: HashMap<ProviderId, u64>,
}

impl LoginModel {
    pub fn check(&mut self, provider: ProviderId, cx: &mut Context<Self>) {
        let rev = self.revision.entry(provider.clone()).or_default();
        *rev += 1;
        let rev = *rev;
        self.checking.insert(provider.clone());
        cx.notify();
        let engine = engine(cx);
        cx.spawn(async move |this, cx| {
            let p = provider.clone();
            let status = io(async move { engine.check_login(&p).await }).await;
            this.update(cx, |this, cx| {
                if this.revision.get(&provider) == Some(&rev) {
                    this.checking.remove(&provider);
                    this.status.insert(provider, status);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn check_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<ProviderId> = engine(cx)
            .registry
            .all()
            .iter()
            .filter(|p| {
                matches!(
                    p.descriptor().auth,
                    lyricbridge_core::provider::AuthKind::Cookie { .. }
                )
            })
            .map(|p| p.id().clone())
            .collect();
        for id in ids {
            self.check(id, cx);
        }
    }
}

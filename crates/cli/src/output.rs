//! Terminal output helpers.

use std::io::Write;

use lyricbridge_core::i18n::{t, tf};
use lyricbridge_core::provider::LoginStatus;
use unicode_width::UnicodeWidthStr;

/// A plain text table that aligns CJK text by display width.
pub struct Table {
    header: Vec<String>,
    rows: Vec<Vec<String>>,
}

const MAX_CELL: usize = 40;

fn clip(s: &str) -> String {
    if s.width() <= MAX_CELL {
        return s.to_owned();
    }
    let mut out = String::new();
    for c in s.chars() {
        if out.width() + unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) > MAX_CELL - 1 {
            break;
        }
        out.push(c);
    }
    out.push('…');
    out
}

impl Table {
    pub fn new(header: Vec<&str>) -> Self {
        Self {
            header: header.into_iter().map(str::to_owned).collect(),
            rows: Vec::new(),
        }
    }

    pub fn row(&mut self, row: Vec<String>) {
        self.rows.push(
            row.into_iter()
                .map(|c| clip(&c.replace(['\n', '\r', '\t'], " ")))
                .collect(),
        );
    }

    pub fn print(&self, out: &mut impl Write) -> std::io::Result<()> {
        let cols = self.header.len();
        let mut widths: Vec<usize> = self.header.iter().map(|h| h.width()).collect();
        for r in &self.rows {
            for (i, c) in r.iter().enumerate().take(cols) {
                widths[i] = widths[i].max(c.width());
            }
        }
        let line = |cells: &[String]| {
            cells
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    if i + 1 == cells.len() {
                        c.clone()
                    } else {
                        format!("{c}{}", " ".repeat(widths[i] - c.width()))
                    }
                })
                .collect::<Vec<_>>()
                .join("  ")
        };
        writeln!(out, "{}", line(&self.header))?;
        writeln!(
            out,
            "{}",
            widths
                .iter()
                .map(|w| "─".repeat(*w))
                .collect::<Vec<_>>()
                .join("  ")
        )?;
        for r in &self.rows {
            writeln!(out, "{}", line(r))?;
        }
        Ok(())
    }
}

pub fn fmt_duration(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let s = ms / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

pub fn status_label(s: &LoginStatus) -> String {
    match s {
        LoginStatus::NotApplicable => "-".into(),
        LoginStatus::NotConfigured => t("Login.State.NotConfigured"),
        LoginStatus::Malformed => t("Login.State.Malformed"),
        LoginStatus::Valid { nickname: Some(n) } => tf("Login.State.ValidAs", &[n]),
        LoginStatus::Valid { nickname: None } => t("Login.State.Valid"),
        LoginStatus::Invalid => t("Login.State.Invalid"),
        LoginStatus::Unknown { reason } => format!("{} ({reason})", t("Login.State.Unknown")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_cjk() {
        let mut t = Table::new(vec!["A", "B"]);
        t.row(vec!["晴天".into(), "x".into()]);
        t.row(vec!["ab".into(), "y".into()]);
        let mut out = Vec::new();
        t.print(&mut out).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert_eq!(s.lines().nth(2).unwrap(), "晴天  x");
        assert_eq!(s.lines().nth(3).unwrap(), "ab    y");
    }
}

//! The findings as a person reads them in a terminal: by file, wrapped, and a click from the code.
//!
//! Only for a terminal. Piped or redirected, `check` prints one finding a line with its whole path
//! -- what CI, the tools beside this repository and every `rg` over that output read.

use std::{fmt::Write as _, path::Path};

/// Where to wrap when nobody says how wide the terminal is, and the widest a line is worth reading.
const WIDEST: usize = 120;

/// Narrower than this, wrapping leaves a word a line and the terminal does better by itself.
const NARROWEST_TEXT: usize = 24;

/// One finding of one file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Finding {
    pub(crate) line: u32,
    pub(crate) column: u32,
    pub(crate) level: Level,
    pub(crate) code: String,
    pub(crate) message: String,
}

/// How serious it is, most serious first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Level {
    Error,
    Warning,
    Note,
    Hint,
}

impl Finding {
    /// The form anything but a terminal gets, whole on one line.
    pub(crate) fn on_one_line(&self, path: &str) -> String {
        format!(
            "{path}:{}:{}: {} {}: {}",
            self.line,
            self.column,
            self.level.word(),
            self.code,
            self.message
        )
    }
}

impl Level {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Note => "note",
            Self::Hint => "hint",
        }
    }

    fn colour(self) -> &'static str {
        match self {
            Self::Error => "31",
            Self::Warning => "33",
            Self::Note => "36",
            Self::Hint => "90",
        }
    }
}

/// How a terminal is written to.
pub(crate) struct Listing {
    width: usize,
    colours: bool,
    editor: Editor,
}

impl Listing {
    /// The listing for whatever stdout is, or `None` where it is not a terminal.
    pub(crate) fn on_stdout(root: &Path) -> Option<Self> {
        use std::io::IsTerminal;
        std::io::stdout().is_terminal().then(|| Self {
            width: terminal_size::terminal_size()
                .map_or(WIDEST, |(width, _)| usize::from(width.0).min(WIDEST)),
            // https://no-color.org: set to anything but nothing.
            colours: std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty()),
            editor: Editor::of(root, |name| std::env::var(name).ok()),
        })
    }

    /// Everything found in the file at `path`, under one heading.
    ///
    /// ```text
    /// src/Order.php
    ///   12:9   error    Undefined method App\Order::totl()
    ///                   undefined-method
    /// ```
    pub(crate) fn file(&self, root: &Path, path: &str, findings: &[Finding]) -> String {
        let mut findings: Vec<&Finding> = findings.iter().collect();
        findings.sort_by_key(|finding| (finding.line, finding.column, finding.level));
        let Some(first) = findings.first() else {
            return String::new();
        };
        // A link has to say where from the top, and the root may be the `.` it was typed as.
        let absolute = std::path::absolute(root.join(path)).unwrap_or_else(|_| root.join(path));
        let mut out = self.linked(&absolute, first, &self.painted("1", path));
        out.push('\n');

        let places: Vec<String> = findings
            .iter()
            .map(|finding| format!("{}:{}", finding.line, finding.column))
            .collect();
        let widest = places.iter().map(String::len).max().unwrap_or_default();
        // Two in, the place, two, the level, two.
        let indent = 2 + widest + 2 + "warning".len() + 2;
        for (finding, place) in findings.into_iter().zip(&places) {
            let level = finding.level;
            let _ = write!(
                out,
                "  {}{}  {}{}  ",
                self.linked(&absolute, finding, place),
                " ".repeat(widest - place.len()),
                self.painted(level.colour(), level.word()),
                " ".repeat("warning".len() - level.word().len()),
            );
            for (nth, line) in wrapped(&finding.message, self.width.saturating_sub(indent))
                .iter()
                .enumerate()
            {
                if nth > 0 {
                    out.push_str(&" ".repeat(indent));
                }
                out.push_str(line);
                out.push('\n');
            }
            let _ = writeln!(
                out,
                "{}{}",
                " ".repeat(indent),
                self.painted("90", &finding.code)
            );
        }
        out
    }

    /// What the run came to: how many of each level, then each code, the most frequent first.
    pub(crate) fn totals(&self, findings: &[Finding]) -> String {
        let mut levels = std::collections::BTreeMap::<Level, usize>::new();
        let mut codes = std::collections::BTreeMap::<&str, (Level, usize)>::new();
        for finding in findings {
            *levels.entry(finding.level).or_default() += 1;
            let code = codes.entry(&finding.code).or_insert((finding.level, 0));
            code.0 = code.0.min(finding.level);
            code.1 += 1;
        }
        let counted: Vec<String> = levels
            .iter()
            .map(|(level, count)| {
                let plural = if *count == 1 { "" } else { "s" };
                self.painted(level.colour(), &format!("{count} {}{plural}", level.word()))
            })
            .collect();
        let mut out = format!("{}\n\n", counted.join(", "));
        let mut ranked: Vec<_> = codes.into_iter().collect();
        ranked.sort_by_key(|(code, (level, count))| (*level, std::cmp::Reverse(*count), *code));
        for (code, (level, count)) in ranked {
            let _ = writeln!(out, "{count:>6}  {}", self.painted(level.colour(), code));
        }
        out
    }

    fn painted(&self, colour: &str, text: &str) -> String {
        match self.colours {
            true => format!("\x1b[{colour}m{text}\x1b[0m"),
            false => text.to_owned(),
        }
    }

    /// `text` as a link to where `finding` is: OSC 8, which a terminal without links shows as the
    /// text alone.
    fn linked(&self, path: &Path, finding: &Finding, text: &str) -> String {
        let url = self.editor.url(path, finding.line, finding.column);
        format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\")
    }
}

/// The address a click opens, with `%file%`, `%line%` and `%column%` to fill in.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Editor(String);

impl Editor {
    /// What the person names in `PHROST_EDITOR_URL`, then the editor this terminal is part of, then
    /// the one whose settings the project keeps. Where that says nothing, or two things, a plain
    /// `file:` address, which opens the file wherever the system opens such files.
    fn of(root: &Path, variable: impl Fn(&str) -> Option<String>) -> Self {
        const ZED: &str = "zed://file%file%:%line%:%column%";
        const VS_CODE: &str = "vscode://file%file%:%line%:%column%";
        const PHPSTORM: &str = "phpstorm://open?file=%file%&line=%line%&column=%column%";

        if let Some(named) = variable("PHROST_EDITOR_URL").filter(|named| !named.is_empty()) {
            return Self(named);
        }
        if variable("ZED_TERM").is_some() {
            return Self(ZED.to_owned());
        }
        if variable("TERM_PROGRAM").as_deref() == Some("vscode") {
            return Self(VS_CODE.to_owned());
        }
        let mut kept = [(".zed", ZED), (".vscode", VS_CODE), (".idea", PHPSTORM)]
            .into_iter()
            .filter(|(directory, _)| root.join(directory).is_dir())
            .map(|(_, url)| url);
        let url = match (kept.next(), kept.next()) {
            (Some(only), None) => only,
            _ => "file://%file%",
        };
        Self(url.to_owned())
    }

    fn url(&self, path: &Path, line: u32, column: u32) -> String {
        self.0
            .replace("%file%", &escaped(&path.to_string_lossy()))
            .replace("%line%", &line.to_string())
            .replace("%column%", &column.to_string())
    }
}

/// A path as an address holds one: every byte that is not plain is written by its number.
fn escaped(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

/// `text` in lines of at most `width` characters, broken between words. A word longer than a line
/// keeps one of its own: half a class name is not one.
fn wrapped(text: &str, width: usize) -> Vec<String> {
    if width < NARROWEST_TEXT {
        return text.lines().map(str::to_owned).collect();
    }
    let mut out = Vec::new();
    for written in text.lines() {
        let mut line = String::new();
        let mut length = 0;
        for word in written.split_whitespace() {
            let word_length = word.chars().count();
            if length > 0 && length + 1 + word_length > width {
                out.push(std::mem::take(&mut line));
                length = 0;
            }
            if length > 0 {
                line.push(' ');
                length += 1;
            }
            line.push_str(word);
            length += word_length;
        }
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests;

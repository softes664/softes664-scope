// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Terminal`], what a script has written as a terminal would show it, read from the log of the scripts.

use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use super::commands::prompt;

/// The most of the log that is shown, bytes: its end. More would hold up the window at every new line.
const MOST: u64 = 256 * 1024;

/// The part of the log that the user sees.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Terminal {
    /// Another one for each terminal of the program.
    pub number: u64,
    pub text: Arc<str>,
    /// Where it begins in the log.
    from: u64,
    /// The length of the log that `text` was read from.
    len: u64,
}

impl Terminal {
    /// A new one behind this one, which begins at `from` in the log and shows the command `line`
    /// until that is read.
    pub fn next(&self, line: &str, from: u64) -> Self {
        Self {
            number: self.number + 1,
            text: format!("{}\n", prompt(line)).into(),
            from,
            len: 0,
        }
    }

    /// Reads the log at `path` again if it has grown; without one the text stays.
    pub fn read(&mut self, path: &Path) -> io::Result<()> {
        let mut log = File::open(path)?;
        let len = log.metadata()?.len();
        if len == self.len {
            return Ok(());
        }
        let from = self.from.max(len.saturating_sub(MOST));
        log.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        log.take(len.saturating_sub(from)).read_to_end(&mut bytes)?;
        self.text = shown(&String::from_utf8_lossy(&bytes)).into();
        self.len = len;
        Ok(())
    }
}

/// `text` without its escape sequences; what follows a carriage return takes the place of its line.
fn shown(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    // where the line begins, and whether the next character begins it anew
    let (mut line, mut again) = (0, false);
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => skip_sequence(&mut chars),
            '\r' => again = true,
            '\n' => {
                shown.push(c);
                (line, again) = (shown.len(), false);
            }
            '\x08' if shown.len() > line => {
                shown.pop();
            }
            _ if c.is_control() && c != '\t' => {}
            _ => {
                if std::mem::take(&mut again) {
                    shown.truncate(line);
                }
                shown.push(c);
            }
        }
    }
    shown
}

/// Takes what belongs to the escape character just read.
fn skip_sequence(chars: &mut std::str::Chars<'_>) {
    match chars.next() {
        // colours, the place of the cursor
        Some('[') => {
            chars.find(|c| ('@'..='~').contains(c));
        }
        // a title or a link, up to BEL or ESC \
        Some(']') => {
            if chars.find(|c| matches!(c, '\x07' | '\x1b')) == Some('\x1b') {
                chars.next();
            }
        }
        // a character set
        Some('(' | ')') => {
            chars.next();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_as_a_terminal_shows_it() {
        for (text, expected) in [
            ("\x1b[1;32mok\x1b[0m\r\nnext\n", "ok\nnext\n"),
            ("load 9 %\rload 10 %\r\x1b[Kdone\nx\r", "done\nx"),
            ("\x1b]0;title\x07a\x1b]8;;http://x\x1b\\b\x1b(Bc", "abc"),
            ("a|\x08/\x08-\x07 \u{e9}\tb", "a- \u{e9}\tb"),
            ("cut \x1b[3", "cut "),
        ] {
            assert_eq!(shown(text), expected, "{text:?}");
        }
    }
}
